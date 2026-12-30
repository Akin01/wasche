//! Sends one campaign message, part by part, and continues a partly sent one.

use anyhow::{Context, Result, anyhow};
use base64::{Engine, prelude::BASE64_STANDARD};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::pin::pin;
use std::time::Duration;
use tracing::{error, info, warn};

use crate::archive::{
    Archive, BroadcastCampaign, BroadcastRecipient, CampaignAttachment, DeliveryLease, DeliveryLog,
    parse_campaign_attachments, unix_now,
};
use crate::whatsapp::WhatsAppEngine;

/// How long a claimed recipient may go without a sign of life from its worker.
pub(crate) const LEASE_TIMEOUT_SECS: i64 = 120;
const LEASE_RENEWAL: Duration = Duration::from_secs(30);
const PAUSE_BETWEEN_FILES: Duration = Duration::from_millis(1500);
/// A send is given up as stalled after this long, plus the time its file takes at the slowest
/// upload speed worth waiting for.
const SEND_TIMEOUT: Duration = Duration::from_secs(120);
const SLOWEST_UPLOAD_BYTES_PER_SEC: u64 = 16 * 1024;
/// How long a started message waits for its sender while another one of the campaign can send.
const SENDER_WAIT_SECS: i64 = 600;

/// Part key of a message without files.
const TEXT_ONLY: &str = "text";

/// Parts of the errors raised before a message leaves this device. After any other error the
/// message may have arrived.
const NOT_SENT_ERRORS: [&str; 4] = [
    "Media upload failed",
    "client is not connected",
    "account is not connected",
    "client is not logged in",
];

/// Sends the parts of a message; tests put a fake in WhatsApp's place. Both return the message ID.
pub(crate) trait PartSender: Sync {
    fn text_part(
        &self,
        to: &str,
        text: &str,
        message_id: &str,
    ) -> impl Future<Output = Result<String>> + Send;

    fn file_part(
        &self,
        to: &str,
        file: &CampaignAttachment,
        data: Vec<u8>,
        caption: Option<&str>,
        message_id: &str,
    ) -> impl Future<Output = Result<String>> + Send;
}

impl PartSender for WhatsAppEngine {
    async fn text_part(&self, to: &str, text: &str, message_id: &str) -> Result<String> {
        self.send_text_with_id(to, text, Some(message_id)).await
    }

    async fn file_part(
        &self,
        to: &str,
        file: &CampaignAttachment,
        data: Vec<u8>,
        caption: Option<&str>,
        message_id: &str,
    ) -> Result<String> {
        let thumbnail = file
            .thumbnail_path
            .as_ref()
            .and_then(|path| std::fs::read(path).ok());
        self.send_media_with_id(
            to,
            data,
            &file.file_name,
            &file.mime_type,
            caption,
            thumbnail,
            file.send_as.as_deref() == Some("document"),
            Some(message_id),
        )
        .await
    }
}

struct FilePart<'a> {
    /// Names the file by its content, so it is recognised after the campaign's attachments were
    /// renamed, reordered or replaced. Counts files with the same content.
    key: String,
    attachment: &'a CampaignAttachment,
    data: Vec<u8>,
}

/// Reads the attachments one at a time, leaving out the ones that cannot be read.
fn read_files(attachments: &[CampaignAttachment]) -> impl Iterator<Item = FilePart<'_>> {
    let mut copies: HashMap<String, usize> = HashMap::new();
    attachments.iter().filter_map(move |attachment| {
        let data = std::fs::read(&attachment.file_path)
            .inspect_err(|e| {
                warn!(
                    "Skipping attachment '{}', it cannot be read: {e}",
                    attachment.file_name
                )
            })
            .ok()?;
        let hash = BASE64_STANDARD.encode(Sha256::digest(&data));
        let copy = copies.entry(hash.clone()).or_default();
        *copy += 1;
        Some(FilePart {
            key: format!("{hash}#{copy}"),
            attachment,
            data,
        })
    })
}

/// Sends the parts of the message that `recipient`, claimed by `account_id`, does not have yet:
/// each attachment with `text` as the caption of the first, or `text` alone. Returns the last
/// message ID, or `None` when the recipient was taken away from this worker meanwhile (campaign
/// aborted or re-run, lease expired), which leaves nothing to record.
pub(crate) async fn deliver<S: PartSender>(
    sender: &S,
    archive: &Archive,
    account_id: &str,
    recipient: &BroadcastRecipient,
    to: &str,
    text: &str,
    attachment_path: Option<&str>,
) -> Result<Option<String>> {
    let delivery = Delivery {
        archive,
        lease: DeliveryLease {
            recipient_id: recipient.id,
            delivery_id: recipient
                .outbound_stanza_id
                .as_deref()
                .context("The recipient was not claimed")?,
            account_id,
        },
    };
    let attachments = parse_campaign_attachments(attachment_path);
    match delivery.send_missing(sender, to, text, &attachments).await {
        Ok(Some(id)) if archive.is_current_delivery(&delivery.lease)? => Ok(Some(id)),
        Err(e) if archive.renew_delivery_lease(&delivery.lease, unix_now())? => Err(e),
        Ok(_) => Ok(None),
        Err(e) => {
            warn!("Send to a recipient no longer claimed failed: {e}");
            Ok(None)
        }
    }
}

struct Delivery<'a> {
    archive: &'a Archive,
    lease: DeliveryLease<'a>,
}

impl Delivery<'_> {
    async fn send_missing<S: PartSender>(
        &self,
        sender: &S,
        to: &str,
        text: &str,
        attachments: &[CampaignAttachment],
    ) -> Result<Option<String>> {
        let earlier = self.archive.message_parts(&self.lease)?;
        let mut last_id = earlier
            .iter()
            .rfind(|part| part.sent)
            .map(|part| part.message_id.clone());
        let mut text_missing =
            !text.trim().is_empty() && !earlier.iter().any(|part| part.sent && part.with_text);
        // A file that may have arrived with the text keeps it: on another file it could show twice.
        let text_file = earlier
            .iter()
            .find(|part| !part.sent && part.with_text)
            .filter(|part| read_files(attachments).any(|file| file.key == part.key));

        let mut pause = false;
        for file in read_files(attachments) {
            if earlier.iter().any(|part| part.sent && part.key == file.key) {
                continue;
            }
            if pause {
                tokio::time::sleep(PAUSE_BETWEEN_FILES).await;
            }
            pause = true;

            let with_text = text_missing && text_file.is_none_or(|part| part.key == file.key);
            let Some(id) = self.begin(&file.key, with_text, None)? else {
                return Ok(None);
            };
            let bytes = file.data.len() as u64;
            info!(
                "[Account '{}'] Sending '{}' ({bytes} bytes, {}) to {to}",
                self.lease.account_id, file.attachment.file_name, file.attachment.mime_type
            );
            let send = sender.file_part(
                to,
                file.attachment,
                file.data,
                with_text.then_some(text),
                &id,
            );
            let limit = SEND_TIMEOUT + Duration::from_secs(bytes / SLOWEST_UPLOAD_BYTES_PER_SEC);
            let is_new = !earlier.iter().any(|part| part.key == file.key);
            last_id = Some(self.finish(&file.key, is_new, limit, send).await?);
            text_missing &= !with_text;
        }

        if text_missing || last_id.is_none() {
            let id = Some(self.lease.delivery_id);
            let Some(id) = self.begin(TEXT_ONLY, true, id)? else {
                return Ok(None);
            };
            let send = sender.text_part(to, text, &id);
            let is_new = !earlier.iter().any(|part| part.key == TEXT_ONLY);
            last_id = Some(self.finish(TEXT_ONLY, is_new, SEND_TIMEOUT, send).await?);
        }
        Ok(last_id)
    }

    fn begin(&self, key: &str, with_text: bool, id: Option<&str>) -> Result<Option<String>> {
        self.archive
            .begin_message_part(&self.lease, key, with_text, id, unix_now())
    }

    /// Waits for `send`, keeping the lease, and records the outcome.
    async fn finish(
        &self,
        key: &str,
        is_new: bool,
        limit: Duration,
        send: impl Future<Output = Result<String>>,
    ) -> Result<String> {
        let mut send = pin!(tokio::time::timeout(limit, send));
        let mut renewal = tokio::time::interval(LEASE_RENEWAL);
        let result = loop {
            tokio::select! {
                result = &mut send => break result
                    .unwrap_or_else(|_| Err(anyhow!("Send timed out after {}s", limit.as_secs()))),
                _ = renewal.tick() => {
                    if let Err(e) = self.archive.renew_delivery_lease(&self.lease, unix_now()) {
                        warn!("Could not renew the lease of a recipient: {e}");
                    }
                }
            }
        };
        match &result {
            Ok(_) => {
                if let Err(e) = self
                    .archive
                    .mark_message_part_sent(&self.lease, key, unix_now())
                {
                    error!("Could not record a sent campaign message: {e}");
                }
            }
            Err(e) => {
                let e = e.to_string();
                // An ID from an earlier attempt stays: that attempt may have arrived.
                if is_new && NOT_SENT_ERRORS.iter().any(|part| e.contains(part)) {
                    self.archive.forget_message_part(&self.lease, key)?;
                }
            }
        }
        result
    }
}

/// A sender of a running campaign, and whether it can send now.
pub(crate) struct PoolSender {
    pub account_id: String,
    pub available: bool,
}

/// Fails the queued recipients in `started` whose sender cannot finish their message, so they do
/// not keep the campaign running: it left the campaign, or was unavailable for
/// [`SENDER_WAIT_SECS`] while another sender was available. Recipients that keep waiting go into
/// `waiting` with the time they started to; `waited` is that map from the previous check.
pub(crate) fn fail_stranded(
    archive: &Archive,
    campaign: &BroadcastCampaign,
    started: Vec<(BroadcastRecipient, String)>,
    pool: &[PoolSender],
    waited: &HashMap<i64, i64>,
    waiting: &mut HashMap<i64, i64>,
    now: i64,
) -> Result<()> {
    let others_send = pool.iter().any(|sender| sender.available);
    for (recipient, account_id) in started {
        let sender = pool
            .iter()
            .find(|sender| sender.account_id.eq_ignore_ascii_case(&account_id));
        let problem = match sender {
            None => "is no longer a sender of this campaign",
            Some(sender) if sender.available || !others_send => continue,
            Some(_) => {
                let since = waited.get(&recipient.id).copied().unwrap_or(now);
                if now - since < SENDER_WAIT_SECS {
                    waiting.insert(recipient.id, since);
                    continue;
                }
                "is not available"
            }
        };
        let reason = format!(
            "'{account_id}' started this message and {problem}. Bring it back and retry to send the rest, or remove this recipient and add it again to send everything from another sender."
        );
        if !archive.fail_queued_recipient(recipient.id, &reason, now)? {
            continue;
        }
        warn!(
            "Campaign #{}: recipient #{} failed: {reason}",
            campaign.id, recipient.id
        );
        let run = archive.create_or_get_active_run(campaign.id, campaign.total_count, now)?;
        archive.record_delivery_log(&DeliveryLog {
            id: 0,
            campaign_id: campaign.id,
            run_id: Some(run.id),
            recipient_id: Some(recipient.id),
            jid: recipient.jid,
            phone_number: recipient.phone_number,
            display_name: recipient.display_name,
            status: "failed".to_string(),
            error_reason: Some(reason),
            message_id: None,
            // Not a send error, so it must not count towards the account's circuit breaker.
            sender_account: None,
            timestamp: now,
        })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archive::NewRecipient;
    use std::path::Path;
    use std::sync::Mutex;

    const TO: &str = "12025550101@s.whatsapp.net";
    const LOST: &str = "Send media failed: request timed out";

    #[derive(Clone, Debug, PartialEq)]
    struct Sent {
        /// The file's content, or the text of a message without files.
        body: String,
        caption: Option<String>,
        id: String,
    }

    type Hook = Box<dyn Fn(&str) + Send + Sync>;

    /// Stands in for WhatsApp: records every send, and fails or stalls on one of the bodies.
    #[derive(Default)]
    struct Phone {
        sent: Mutex<Vec<Sent>>,
        fails_on: Option<(&'static str, &'static str)>,
        stalls_on: Option<&'static str>,
        takes: Duration,
        during_send: Option<Hook>,
    }

    impl Phone {
        fn failing(body: &'static str, error: &'static str) -> Self {
            Self {
                fails_on: Some((body, error)),
                ..Self::default()
            }
        }

        async fn send(&self, body: String, caption: Option<&str>, id: &str) -> Result<String> {
            self.sent.lock().unwrap().push(Sent {
                body: body.clone(),
                caption: caption.map(ToString::to_string),
                id: id.to_string(),
            });
            if let Some(hook) = &self.during_send {
                hook(&body);
            }
            tokio::time::sleep(self.takes).await;
            if self.stalls_on == Some(body.as_str()) {
                std::future::pending::<()>().await;
            }
            match self.fails_on {
                Some((failing, error)) if failing == body => Err(anyhow!(error)),
                _ => Ok(id.to_string()),
            }
        }

        /// The bodies sent, each with whether it carried the text.
        fn bodies(&self) -> Vec<(String, bool)> {
            let sent = self.sent.lock().unwrap();
            sent.iter()
                .map(|s| (s.body.clone(), s.caption.is_some()))
                .collect()
        }

        fn id_of(&self, body: &str) -> String {
            let sent = self.sent.lock().unwrap();
            sent.iter().find(|s| s.body == body).unwrap().id.clone()
        }
    }

    impl PartSender for Phone {
        async fn text_part(&self, _to: &str, text: &str, id: &str) -> Result<String> {
            self.send(text.to_string(), None, id).await
        }

        async fn file_part(
            &self,
            _to: &str,
            _file: &CampaignAttachment,
            data: Vec<u8>,
            caption: Option<&str>,
            id: &str,
        ) -> Result<String> {
            self.send(String::from_utf8(data).unwrap(), caption, id)
                .await
        }
    }

    /// A running campaign from the accounts `sales` and `support` to one recipient.
    struct Campaign {
        archive: Archive,
        dir: tempfile::TempDir,
        id: i64,
        now: i64,
    }

    impl Campaign {
        fn new(files: &[&str]) -> Self {
            let dir = tempfile::tempdir().unwrap();
            let archive = Archive::open(dir.path().join("archive.db")).unwrap();
            let now = unix_now();
            let id = archive
                .create_campaign("sales,support", "C", "Hello", None, 10, 20, None, now)
                .unwrap();
            let campaign = Self {
                archive,
                dir,
                id,
                now,
            };
            campaign.add_recipient("+12025550101");
            campaign.attach(files);
            campaign.set_status("running");
            campaign
        }

        fn add_recipient(&self, phone: &str) {
            let recipient = NewRecipient {
                jid: format!("{}@s.whatsapp.net", &phone[1..]),
                phone_number: phone.to_string(),
                display_name: None,
                custom_fields_json: None,
            };
            self.archive.add_recipients(self.id, &[recipient]).unwrap();
        }

        /// Replaces the attachments; each file holds its own name.
        fn attach(&self, files: &[&str]) {
            let files: Vec<CampaignAttachment> = files
                .iter()
                .enumerate()
                .map(|(i, content)| self.file(&format!("{i}.jpg"), content))
                .collect();
            let json = serde_json::to_string(&files).unwrap();
            self.archive
                .update_campaign_attachment(self.id, Some(&json), self.now)
                .unwrap();
        }

        fn file(&self, name: &str, content: &str) -> CampaignAttachment {
            let path = self.dir.path().join(name);
            std::fs::write(&path, content).unwrap();
            CampaignAttachment {
                file_name: name.to_string(),
                file_path: path.to_string_lossy().into_owned(),
                mime_type: "image/jpeg".to_string(),
                file_size: content.len() as u64,
                thumbnail_path: None,
                send_as: None,
            }
        }

        fn set_status(&self, status: &str) {
            self.archive
                .update_campaign_status(self.id, status, self.now)
                .unwrap();
        }

        fn claim(&self, account_id: &str) -> Option<BroadcastRecipient> {
            // Late enough for every scheduled retry.
            self.archive
                .claim_next_recipient(self.id, account_id, self.now + 3600)
                .unwrap()
        }

        async fn send(&self, phone: &Phone, r: &BroadcastRecipient) -> Result<Option<String>> {
            let campaign = self.archive.get_campaign(self.id).unwrap().unwrap();
            let files = campaign.attachment_path.as_deref();
            deliver(phone, &self.archive, "sales", r, TO, "Hello", files).await
        }

        /// One attempt by `sales`, with the outcome stored as the worker does.
        async fn attempt(&self, phone: &Phone) {
            let recipient = self.claim("sales").expect("a recipient to claim");
            match self.send(phone, &recipient).await {
                Ok(Some(_)) => {
                    self.archive
                        .update_recipient_status(recipient.id, "sent", None, Some(self.now))
                }
                Ok(None) => Ok(()),
                Err(e) => self.archive.record_recipient_retry(
                    recipient.id,
                    recipient.retry_count + 1,
                    30,
                    &e.to_string(),
                    self.now,
                ),
            }
            .unwrap();
        }

        fn reopen(&mut self) {
            self.archive = Archive::open(self.dir.path().join("archive.db")).unwrap();
        }

        fn recipient(&self) -> BroadcastRecipient {
            self.archive
                .list_recipients_for_campaign(self.id, None, None, 1, 0)
                .unwrap()
                .remove(0)
        }

        fn fail_stranded(&self, pool: &[(&str, bool)], waited: &mut HashMap<i64, i64>, now: i64) {
            let pool: Vec<PoolSender> = pool
                .iter()
                .map(|(account_id, available)| PoolSender {
                    account_id: account_id.to_string(),
                    available: *available,
                })
                .collect();
            let campaign = self.archive.get_campaign(self.id).unwrap().unwrap();
            let started = self.archive.started_recipients(self.id).unwrap();
            let previous = std::mem::take(waited);
            fail_stranded(
                &self.archive,
                &campaign,
                started,
                &pool,
                &previous,
                waited,
                now,
            )
            .unwrap();
        }
    }

    fn bodies(expected: &[(&str, bool)]) -> Vec<(String, bool)> {
        expected
            .iter()
            .map(|(body, text)| (body.to_string(), *text))
            .collect()
    }

    #[tokio::test(start_paused = true)]
    async fn every_kind_of_retry_sends_only_the_missing_files() {
        type Requeue = fn(&mut Campaign, i64);
        let requeues: [(&str, Requeue); 6] = [
            ("automatic retry", |_, _| {}),
            ("daemon start", |c, _| {
                c.claim("sales").unwrap();
                c.reopen();
            }),
            ("stale lease", |c, _| {
                c.claim("sales").unwrap();
                let later = c.now + 3600 + LEASE_TIMEOUT_SECS + 1;
                let count = c
                    .archive
                    .recover_stale_leases(c.id, LEASE_TIMEOUT_SECS, later);
                assert_eq!(count.unwrap(), 1);
            }),
            ("retry failed", |c, id| {
                c.archive
                    .update_recipient_status(id, "failed", Some(LOST), Some(c.now))
                    .unwrap();
                c.archive.retry_failed_recipients(c.id, c.now).unwrap();
            }),
            ("resend aborted", |c, _| {
                c.archive.abort_campaign(c.id, c.now).unwrap();
                c.archive.retry_aborted_recipients(c.id, c.now).unwrap();
            }),
            ("requeue one", |c, id| {
                c.archive
                    .update_recipient_status(id, "failed", Some(LOST), Some(c.now))
                    .unwrap();
                c.archive.requeue_recipient(c.id, id, c.now).unwrap();
            }),
        ];
        for (name, requeue) in requeues {
            let mut campaign = Campaign::new(&["a", "b", "c"]);
            let first = Phone::failing("b", LOST);
            campaign.attempt(&first).await;
            assert_eq!(
                first.bodies(),
                bodies(&[("a", true), ("b", false)]),
                "{name}"
            );

            let id = campaign.recipient().id;
            requeue(&mut campaign, id);
            let second = Phone::default();
            campaign.attempt(&second).await;
            assert_eq!(
                second.bodies(),
                bodies(&[("b", false), ("c", false)]),
                "{name}"
            );
            // Whether "b" arrived is unknown, so WhatsApp must be able to recognise it.
            assert_eq!(second.id_of("b"), first.id_of("b"), "{name}");
            assert_eq!(campaign.recipient().status, "sent", "{name}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn send_to_new_continues_an_aborted_new_recipient() {
        let campaign = Campaign::new(&["a", "b"]);
        campaign.attempt(&Phone::default()).await;
        campaign.add_recipient("+12025550102");
        campaign.attempt(&Phone::failing("b", LOST)).await;
        campaign
            .archive
            .abort_campaign(campaign.id, campaign.now)
            .unwrap();
        campaign
            .archive
            .send_to_new_recipients(campaign.id, campaign.now)
            .unwrap();

        let phone = Phone::default();
        campaign.attempt(&phone).await;
        assert_eq!(phone.bodies(), bodies(&[("b", false)]));
    }

    #[tokio::test(start_paused = true)]
    async fn a_crash_during_a_file_continues_with_that_file() {
        let mut campaign = Campaign::new(&["a", "b", "c"]);
        let first = Phone {
            stalls_on: Some("b"),
            ..Phone::default()
        };
        let recipient = campaign.claim("sales").unwrap();
        let crash =
            tokio::time::timeout(Duration::from_secs(10), campaign.send(&first, &recipient));
        assert!(crash.await.is_err());

        campaign.reopen();
        let second = Phone::default();
        campaign.attempt(&second).await;
        assert_eq!(second.bodies(), bodies(&[("b", false), ("c", false)]));
        assert_eq!(second.id_of("b"), first.id_of("b"));
    }

    #[tokio::test(start_paused = true)]
    async fn a_crash_after_the_last_file_sends_nothing_again() {
        for files in [&["a", "b"][..], &[]] {
            let mut campaign = Campaign::new(files);
            let recipient = campaign.claim("sales").unwrap();
            let id = campaign.send(&Phone::default(), &recipient).await.unwrap();
            assert!(id.is_some());

            campaign.reopen();
            let phone = Phone::default();
            let recipient = campaign.claim("sales").unwrap();
            assert_eq!(campaign.send(&phone, &recipient).await.unwrap(), id);
            assert_eq!(phone.bodies(), []);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn starting_over_sends_everything_with_new_ids() {
        let campaign = Campaign::new(&["a", "b"]);
        let everything = bodies(&[("a", true), ("b", false)]);
        let first = Phone::default();
        campaign.attempt(&first).await;

        campaign
            .archive
            .rerun_campaign(campaign.id, campaign.now)
            .unwrap();
        let rerun = Phone::failing("b", LOST);
        campaign.attempt(&rerun).await;
        assert_eq!(rerun.bodies(), everything);
        assert_ne!(rerun.id_of("a"), first.id_of("a"));

        // Re-run all also starts over for a partly sent recipient.
        campaign
            .archive
            .rerun_campaign(campaign.id, campaign.now)
            .unwrap();
        let rerun = Phone::default();
        campaign.attempt(&rerun).await;
        assert_eq!(rerun.bodies(), everything);

        let id = campaign.recipient().id;
        campaign
            .archive
            .requeue_recipient(campaign.id, id, campaign.now)
            .unwrap();
        let resend = Phone::default();
        campaign.attempt(&resend).await;
        assert_eq!(resend.bodies(), everything);

        // A duplicated campaign has its own recipients, who received nothing yet.
        let copy = campaign
            .archive
            .duplicate_campaign(campaign.id, None, true, campaign.now)
            .unwrap();
        let copied = campaign
            .archive
            .claim_next_recipient(copy, "sales", campaign.now)
            .unwrap()
            .unwrap();
        let phone = Phone::default();
        campaign.send(&phone, &copied).await.unwrap();
        assert_eq!(phone.bodies(), everything);
    }

    #[tokio::test(start_paused = true)]
    async fn edited_attachments_neither_repeat_nor_lose_a_file_or_the_text() {
        // (attachments and failing file of the first attempt, then attachments and sends of the
        // second)
        type Case<'a> = (
            &'a [&'a str],
            &'static str,
            &'a [&'a str],
            &'a [(&'a str, bool)],
        );
        let cases: [Case; 6] = [
            // Reordered, with a new file in front of the ones already sent.
            (
                &["a", "b"],
                "b",
                &["new", "b", "a"],
                &[("new", false), ("b", false)],
            ),
            // The file that may have arrived with the text moved back: the text stays on it.
            (&["a", "b"], "a", &["b", "a"], &[("b", false), ("a", true)]),
            // That file is gone, so the text goes with the next one, or alone.
            (&["a", "b"], "a", &["b"], &[("b", true)]),
            (&["a", "b"], "a", &[], &[("Hello", false)]),
            // Everything left was sent.
            (&["a", "b"], "b", &["a"], &[]),
            // Two files with the same content are two files.
            (
                &["a", "a", "b"],
                "b",
                &["a", "a", "a", "b"],
                &[("a", false), ("b", false)],
            ),
        ];
        for (before, failing, after, expected) in cases {
            let campaign = Campaign::new(before);
            campaign.attempt(&Phone::failing(failing, LOST)).await;
            campaign.attach(after);
            let phone = Phone::default();
            campaign.attempt(&phone).await;
            assert_eq!(phone.bodies(), bodies(expected), "{before:?} -> {after:?}");
            assert_eq!(campaign.recipient().status, "sent");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn the_text_survives_missing_files() {
        for (missing, expected) in [
            (&["0.jpg"][..], &[("b", true)][..]),
            (&["0.jpg", "1.jpg"], &[("Hello", false)]),
        ] {
            let campaign = Campaign::new(&["a", "b"]);
            for name in missing {
                std::fs::remove_file(campaign.dir.path().join(name)).unwrap();
            }
            let phone = Phone::default();
            campaign.attempt(&phone).await;
            assert_eq!(phone.bodies(), bodies(expected));
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_long_send_keeps_the_recipient() {
        let campaign = Campaign::new(&["a"]);
        let recipient = campaign.claim("sales").unwrap();
        let archive = campaign.archive.clone();
        let (campaign_id, recipient_id) = (campaign.id, recipient.id);
        let delivery_id = recipient.outbound_stanza_id.clone().unwrap();
        // SQLite sees the real clock, so age the lease instead: only a renewal while the file is
        // being sent makes it fresh again.
        let phone = Phone {
            takes: Duration::from_secs(100),
            during_send: Some(Box::new(move |_| {
                let lease = DeliveryLease {
                    recipient_id,
                    delivery_id: &delivery_id,
                    account_id: "sales",
                };
                assert!(archive.renew_delivery_lease(&lease, 1000).unwrap());
            })),
            ..Phone::default()
        };
        let watch = async {
            tokio::time::sleep(Duration::from_secs(90)).await;
            let stale =
                campaign
                    .archive
                    .recover_stale_leases(campaign_id, LEASE_TIMEOUT_SECS, unix_now());
            assert_eq!(stale.unwrap(), 0);
            assert!(campaign.claim("support").is_none());
        };
        let (sent, ()) = tokio::join!(campaign.send(&phone, &recipient), watch);
        assert!(sent.unwrap().is_some());
    }

    #[tokio::test(start_paused = true)]
    async fn a_stalled_send_is_given_up_and_retried() {
        let campaign = Campaign::new(&["a", "b"]);
        let stalled = Phone {
            stalls_on: Some("b"),
            ..Phone::default()
        };
        campaign.attempt(&stalled).await;
        let reason = campaign.recipient().error_reason.unwrap();
        // The worker retries errors with "timed out".
        assert!(reason.contains("timed out"), "{reason}");

        let phone = Phone::default();
        campaign.attempt(&phone).await;
        assert_eq!(phone.bodies(), bodies(&[("b", false)]));
        assert_eq!(phone.id_of("b"), stalled.id_of("b"));
    }

    #[tokio::test(start_paused = true)]
    async fn an_abort_stops_the_remaining_files() {
        let campaign = Campaign::new(&["a", "b"]);
        let (archive, id, now) = (campaign.archive.clone(), campaign.id, campaign.now);
        let phone = Phone {
            during_send: Some(Box::new(move |_| archive.abort_campaign(id, now).unwrap())),
            ..Phone::default()
        };
        campaign.attempt(&phone).await;
        assert_eq!(phone.bodies(), bodies(&[("a", true)]));
        assert_eq!(campaign.recipient().status, "cancelled");
    }

    #[tokio::test(start_paused = true)]
    async fn only_the_first_sender_continues_a_started_message() {
        for (files, failing) in [(&["a", "b"][..], "b"), (&[], "Hello")] {
            let campaign = Campaign::new(files);
            campaign.attempt(&Phone::failing(failing, LOST)).await;
            assert!(campaign.claim("support").is_none());
            assert!(campaign.claim("sales").is_some());
        }
        // Nothing left this device, so any sender can take over.
        for error in NOT_SENT_ERRORS {
            let campaign = Campaign::new(&["a", "b"]);
            campaign.attempt(&Phone::failing("a", error)).await;
            assert!(campaign.claim("support").is_some(), "{error}");
        }
        // The second attempt did not send it, but the first may have.
        let campaign = Campaign::new(&["a"]);
        campaign.attempt(&Phone::failing("a", LOST)).await;
        campaign
            .attempt(&Phone::failing("a", NOT_SENT_ERRORS[0]))
            .await;
        assert!(campaign.claim("support").is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn a_recipient_does_not_wait_forever_for_its_sender() {
        let campaign = Campaign::new(&["a", "b"]);
        campaign.attempt(&Phone::failing("b", LOST)).await;
        let status = || campaign.recipient().status;
        let mut waited = HashMap::new();
        let now = campaign.now;

        // Nobody can send: the recipient waits like the rest of the queue.
        let nobody = [("sales", false), ("support", false)];
        campaign.fail_stranded(&nobody, &mut waited, now);
        campaign.fail_stranded(&nobody, &mut waited, now + 9000);
        assert_eq!(status(), "queued");

        // The time to wait starts over once the sender is back.
        let offline = [("sales", false), ("support", true)];
        campaign.fail_stranded(&offline, &mut waited, now);
        campaign.fail_stranded(
            &[("sales", true), ("support", true)],
            &mut waited,
            now + 500,
        );
        campaign.fail_stranded(&offline, &mut waited, now + 700);
        campaign.fail_stranded(&offline, &mut waited, now + 700 + SENDER_WAIT_SECS - 1);
        assert_eq!(status(), "queued");
        campaign.fail_stranded(&offline, &mut waited, now + 700 + SENDER_WAIT_SECS);
        assert_eq!(status(), "failed");
        assert!(
            !campaign
                .archive
                .has_pending_recipients(campaign.id)
                .unwrap()
        );
        let stored = campaign.archive.get_campaign(campaign.id).unwrap().unwrap();
        assert_eq!(stored.failed_count, 1);

        // Removed from the campaign: fails at once. Back in it, the message continues.
        campaign
            .archive
            .retry_failed_recipients(campaign.id, now)
            .unwrap();
        campaign.fail_stranded(&[("support", true)], &mut waited, now);
        assert_eq!(status(), "failed");
        campaign
            .archive
            .retry_failed_recipients(campaign.id, now)
            .unwrap();
        campaign.fail_stranded(&[("Sales", true), ("support", true)], &mut waited, now);
        let phone = Phone::default();
        campaign.attempt(&phone).await;
        assert_eq!(phone.bodies(), bodies(&[("b", false)]));

        // Its errors are not the account's.
        let errors = campaign.archive.get_account_consecutive_errors("sales");
        assert_eq!(errors.unwrap(), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn a_renamed_sender_continues_its_messages() {
        let campaign = Campaign::new(&["a", "b"]);
        campaign.attempt(&Phone::failing("b", LOST)).await;
        campaign
            .archive
            .rename_managed_account("sales", "shop")
            .unwrap();
        assert!(campaign.claim("sales").is_none());
        assert!(campaign.claim("shop").is_some());
    }

    #[tokio::test(start_paused = true)]
    async fn deleting_a_recipient_or_campaign_deletes_its_progress() {
        let campaign = Campaign::new(&["a", "b"]);
        let database = rusqlite::Connection::open(campaign.dir.path().join("archive.db")).unwrap();
        let parts = || -> i64 {
            database
                .query_row("SELECT COUNT(*) FROM broadcast_message_parts", [], |r| {
                    r.get(0)
                })
                .unwrap()
        };
        campaign.attempt(&Phone::default()).await;
        assert_eq!(parts(), 2);
        let id = campaign.recipient().id;
        campaign
            .archive
            .delete_recipients(campaign.id, &[id])
            .unwrap();
        assert_eq!(parts(), 0);

        campaign.add_recipient("+12025550102");
        campaign.attempt(&Phone::default()).await;
        assert_eq!(parts(), 2);
        campaign.archive.delete_campaign(campaign.id).unwrap();
        assert_eq!(parts(), 0);
    }

    /// `path` as v0.5.0 leaves it: no parts table, message IDs on every attempted recipient.
    fn downgrade(path: &Path) {
        let database = rusqlite::Connection::open(path).unwrap();
        database
            .execute_batch(
                "DROP TABLE broadcast_message_parts;
                 UPDATE broadcast_recipients SET outbound_stanza_id = '3EB0000000000000000001';",
            )
            .unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn recipients_of_an_older_version_get_the_whole_message() {
        for status in ["queued", "typing", "failed"] {
            let mut campaign = Campaign::new(&["a", "b"]);
            let id = campaign.recipient().id;
            campaign
                .archive
                .update_recipient_status(id, status, None, None)
                .unwrap();
            downgrade(&campaign.dir.path().join("archive.db"));
            campaign.reopen();
            if status == "failed" {
                campaign
                    .archive
                    .retry_failed_recipients(campaign.id, campaign.now)
                    .unwrap();
            }
            let phone = Phone::default();
            campaign.attempt(&phone).await;
            assert_eq!(phone.bodies(), bodies(&[("a", true), ("b", false)]));
        }
    }
}
