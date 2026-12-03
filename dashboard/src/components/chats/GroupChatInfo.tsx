import { Show } from 'solid-js';
import { chatDetailError } from '../store';
import type { GroupChatDetail } from '../types';
import { MaskedPhone } from '../MaskedPhone';
import { formatDateTime, formatDisappearing, phoneLabel, ROLE_LABEL } from './format';
import { INFO_CARD, INFO_CARD_TITLE, InfoRows } from './InfoRows';

/** Description, metadata and settings of the open group. */
export default function GroupChatInfo(props: { detail: GroupChatDetail | null }) {
  return (
    <Show
      when={props.detail}
      fallback={
        <p class="py-10 text-center text-xs text-text-muted" role="status">
          {chatDetailError()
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
          <div class="grid gap-4 p-5 max-[900px]:p-3 sm:grid-cols-2 content-start">
            <section class={`${INFO_CARD} sm:col-span-2`} aria-labelledby="gc-info-description">
              <h3 id="gc-info-description" class={INFO_CARD_TITLE}>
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

            <section class={INFO_CARD} aria-labelledby="gc-info-metadata">
              <h3 id="gc-info-metadata" class={INFO_CARD_TITLE}>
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

            <section class={INFO_CARD} aria-labelledby="gc-info-settings">
              <h3 id="gc-info-settings" class={INFO_CARD_TITLE}>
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
                <p class="sm:col-span-2 text-[11px] text-text-muted">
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
