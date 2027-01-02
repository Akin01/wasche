import { createSignal, onSettled, Show } from 'solid-js';
import {
  accounts,
  confirmPairingReset,
  fetchAccounts,
  resetPairing,
  setActiveModal,
  setLinkHistoryDays,
  showToast
} from '../store';
import LinkHistoryField from '../LinkHistoryField';
import { MaskedPhone, TextWithMaskedPhones } from '../MaskedPhone';

interface PairingSession {
  status?: string;
  /** The linked number: it has to be unlinked before there is a code. */
  phone_number?: string | null;
  /** Why the account can't connect. */
  error?: string | null;
  /** The code that can be entered on the phone now. */
  pairing_code?: string | null;
}

async function readSession(accountId: string): Promise<PairingSession> {
  const res = await fetch(`/api/accounts/${encodeURIComponent(accountId)}/qr`);
  const data = await res.json();
  if (!res.ok) throw new Error(data.error || `HTTP ${res.status}`);
  return data;
}

export default function PairPhoneModal(props: { accountId: string; onClose: () => void }) {
  const [session, setSession] = createSignal<PairingSession | null>(null);
  const [hadCode, setHadCode] = createSignal(false);
  const [requesting, setRequesting] = createSignal(false);
  const [pairPhoneInput, setPairPhoneInput] = createSignal('');
  const [savingDays, setSavingDays] = createSignal(false);
  const pairCode = () => (requesting() ? null : session()?.pairing_code);
  const codeIsVoid = () => hadCode() && !requesting() && !pairCode();
  let isOpen = true;
  let isRequesting = false;
  let requests = 0;

  const linkDays = () =>
    accounts().find((a) => a.account_id === props.accountId)?.link_history_days ?? 365;
  /** A new period restarts pairing, so it is set before a code is requested. */
  const changeLinkDays = async (days: number) => {
    if (days === linkDays()) return;
    setSavingDays(true);
    try {
      await setLinkHistoryDays(props.accountId, days);
    } catch (e: unknown) {
      showToast(e instanceof Error ? e.message : String(e), 'error');
    } finally {
      setSavingDays(false);
    }
  };

  /**
   * Without a link, the connection to WhatsApp ends after a few minutes: starts a new one when
   * there is none that can give a code. Returns false when a number is linked.
   */
  const startSession = async (accountId: string) => {
    let now = await readSession(accountId);
    if (now.phone_number) return false;
    if (now.status === 'Pairing') return true;
    const { reset, error } = await resetPairing(accountId, true);
    if (error) throw new Error(error);
    if (!reset) return false;
    const deadline = Date.now() + 20_000;
    while (isOpen && now.status !== 'Pairing' && Date.now() < deadline) {
      await new Promise((r) => setTimeout(r, 500));
      now = await readSession(accountId);
    }
    return true;
  };

  const handleRequestCode = async () => {
    const accountId = props.accountId;
    const phone = pairPhoneInput().trim();
    if (!phone) {
      showToast('Enter a phone number', 'error');
      return;
    }
    isRequesting = true;
    requests++;
    setRequesting(true);
    try {
      const canLink = await startSession(accountId);
      if (!isOpen) return;
      if (!canLink) {
        confirmPairingReset(accountId, 'pair_phone');
        return;
      }
      const res = await fetch(`/api/accounts/${encodeURIComponent(accountId)}/pair-phone`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ phone })
      });
      const data = await res.json();
      if (data.pairing_code) {
        setHadCode(true);
        setSession({ status: 'Pairing', pairing_code: data.pairing_code });
      } else {
        showToast(data.error || 'Could not request a pairing code', 'error');
      }
    } catch (e: unknown) {
      const msg = e instanceof Error ? e.message : String(e);
      showToast(`Could not request a pairing code: ${msg}`, 'error');
    } finally {
      isRequesting = false;
      setRequesting(false);
    }
  };

  onSettled(() => {
    const accountId = props.accountId;
    const poll = async () => {
      if (isRequesting) return;
      const before = requests;
      try {
        const now = await readSession(accountId);
        // A code that was requested in the meantime is newer than this answer.
        if (!isOpen || requests !== before) return;
        if (now.status === 'Connected') {
          clearInterval(timer);
          showToast(`Account '${accountId}' connected`, 'success');
          await fetchAccounts();
          if (isOpen) setActiveModal(null);
          return;
        }
        if (now.pairing_code) setHadCode(true);
        setSession(now);
      } catch {}
    };
    const timer = window.setInterval(poll, 2000);
    poll();
    return () => {
      isOpen = false;
      clearInterval(timer);
    };
  });

  return (
    <div class="space-y-4">
      <Show
        when={!session()?.phone_number}
        fallback={
          <div class="p-4 bg-panel rounded-xl border border-border-light text-center text-xs text-text-muted space-y-2">
            <span class="font-medium text-text-main block">
              Linked to <MaskedPhone value={`+${session()?.phone_number}`} />
              {hadCode() ? ', connecting…' : ', but offline'}
            </span>
            <p class="m-0 leading-relaxed">
              {hadCode()
                ? 'This window closes when the account is connected.'
                : 'If you removed the device in WhatsApp on the phone, link it again with a new code.'}
            </p>
          </div>
        }
      >
        <p class="text-xs text-text-muted">
          Enter the phone number with its country code. You get an 8-character code to enter in
          WhatsApp on that phone.
        </p>
        <Show when={session()?.error}>
          <div class="p-4 bg-panel rounded-xl border border-border-light text-xs text-text-muted space-y-1">
            <span class="font-medium text-text-main block">This account can't connect</span>
            <p class="m-0 leading-relaxed wrap-anywhere">
              <TextWithMaskedPhones text={session()?.error ?? ''} />
            </p>
          </div>
        </Show>
        <div>
          <label class="block text-xs font-semibold text-text-muted mb-1.5">Phone number</label>
          <input
            type="text"
            class="w-full bg-panel border border-border-light rounded-xl px-3.5 py-2.5 text-sm text-text-main focus:outline-none focus:border-accent"
            placeholder="e.g. 628123456789"
            value={pairPhoneInput()}
            onInput={(e) => setPairPhoneInput(e.currentTarget.value)}
          />
        </div>
        <fieldset class="m-0 p-0 border-0 min-w-0">
          <legend class="block text-xs font-semibold text-text-muted mb-1.5">
            History to load when linking
          </legend>
          <LinkHistoryField
            days={linkDays()}
            onChange={changeLinkDays}
            disabled={savingDays() || requesting() || !!pairCode()}
          />
        </fieldset>

        <div aria-live="polite">
          <Show when={pairCode()}>
            <div class="mt-4 p-4 bg-panel rounded-xl border border-accent text-center space-y-2">
              <span class="text-xs text-text-muted block">
                On the phone, open WhatsApp and tap{' '}
                <strong>
                  Settings &rarr; Linked Devices &rarr; Link a Device &rarr; Link with phone number
                  instead
                </strong>
                . Then enter this code:
              </span>
              {/* Two groups as on the phone; selected and copied without a space. */}
              <strong class="text-2xl font-mono text-accent tracking-widest block select-all">
                <span>{pairCode()?.slice(0, 4)}</span>
                <span class="ml-4">{pairCode()?.slice(4)}</span>
              </strong>
              <span class="text-[11px] text-text-muted block">
                The code works for 3 minutes. Keep this window open until the account is connected.
              </span>
            </div>
          </Show>
          <Show when={codeIsVoid()}>
            <p class="mt-4 mb-0 p-4 bg-panel rounded-xl border border-warning text-center text-xs text-text-main">
              The code no longer works. Request a new one.
            </p>
          </Show>
        </div>
      </Show>

      <div class="flex items-center justify-end gap-2.5 pt-4 border-t border-border">
        <button class="btn-cancel leading-(--text-xs--line-height)" onClick={() => props.onClose()}>
          Cancel
        </button>
        <Show
          when={session()?.phone_number}
          fallback={
            <button
              class="btn-accent leading-(--text-xs--line-height)"
              onClick={handleRequestCode}
              disabled={requesting() || savingDays()}
            >
              {requesting()
                ? 'Requesting…'
                : hadCode()
                  ? 'Request a new code'
                  : 'Request pairing code'}
            </button>
          }
        >
          <Show when={!hadCode()}>
            <button
              class="btn-accent leading-(--text-xs--line-height)"
              onClick={() => confirmPairingReset(props.accountId, 'pair_phone')}
            >
              Get a new pairing code
            </button>
          </Show>
        </Show>
      </div>
    </div>
  );
}
