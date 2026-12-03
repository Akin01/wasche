import { createUniqueId, Show } from 'solid-js';
import type { GroupChatDetail } from '../types';
import { MaskedPhone } from '../MaskedPhone';
import { formatDateTime, formatDisappearing, phoneLabel, ROLE_LABEL } from './format';
import { INFO_CARD, INFO_CARD_TITLE, InfoRows } from './InfoRows';

/** Description, metadata and settings of the open group; `failed`: details failed, none cached. */
export default function GroupChatInfo(props: { detail: GroupChatDetail | null; failed: boolean }) {
  const id = createUniqueId();
  return (
    <Show
      when={props.detail}
      fallback={
        <p class="py-10 text-center text-xs text-text-muted" role="status">
          {props.failed
            ? 'Group details are unavailable until they load.'
            : 'Loading group details…'}
        </p>
      }
    >
      {(d) => {
        const person = (name: string | null, phone: string | null, jid: string | null) =>
          name ||
          (phone ? <MaskedPhone value={phoneLabel(phone)} /> : jid ? jid.split('@')[0] : null);
        return (
          <div class="grid gap-3 p-4 content-start">
            <section class={INFO_CARD} aria-labelledby={`${id}-description`}>
              <h3 id={`${id}-description`} class={INFO_CARD_TITLE}>
                Group description
              </h3>
              <Show
                when={d().description?.trim()}
                fallback={<p class="text-[13px] text-text-muted">No description</p>}
              >
                <p class="text-[13px] leading-[18px] text-text-main whitespace-pre-wrap break-words">
                  {d().description}
                </p>
              </Show>
              <Show when={d().description_owner || d().description_time}>
                <p class="mt-2 text-[11px] text-text-muted">
                  Set
                  <Show when={d().description_owner}>
                    {' by '}
                    {person(d().description_owner_name, null, d().description_owner)}
                  </Show>
                  <Show when={d().description_time}>{(t) => <> on {formatDateTime(t())}</>}</Show>
                </p>
              </Show>
            </section>

            <section class={INFO_CARD} aria-labelledby={`${id}-metadata`}>
              <h3 id={`${id}-metadata`} class={INFO_CARD_TITLE}>
                Group metadata
              </h3>
              <InfoRows
                rows={[
                  [
                    'Group JID',
                    <span class="font-mono" title={d().jid}>
                      {d().jid}
                    </span>
                  ],
                  [
                    'Creator',
                    person(d().creator_name, d().creator_phone, d().creator) ?? 'Unknown'
                  ],
                  ['Created', d().creation_time ? formatDateTime(d().creation_time!) : 'Unknown']
                ]}
              />
            </section>

            <section class={INFO_CARD} aria-labelledby={`${id}-settings`}>
              <h3 id={`${id}-settings`} class={INFO_CARD_TITLE}>
                Settings &amp; role
              </h3>
              <InfoRows
                rows={[
                  ['Who can send messages', d().is_announcement ? 'Only admins' : 'Everyone'],
                  ['Who can edit group info', d().is_locked ? 'Only admins' : 'Everyone'],
                  ['Disappearing messages', formatDisappearing(d().ephemeral_secs)],
                  [
                    'Your role',
                    d().left_at
                      ? 'Left the group'
                      : d().self_role
                        ? ROLE_LABEL[d().self_role!]
                        : 'Not a participant'
                  ]
                ]}
              />
            </section>

            <Show when={d().metadata_fetched_at}>
              {(t) => (
                <p class="text-[11px] text-text-muted">
                  Details fetched {formatDateTime(t())}
                  {d().connected ? '' : ' · number offline, showing cached details'}
                </p>
              )}
            </Show>
          </div>
        );
      }}
    </Show>
  );
}
