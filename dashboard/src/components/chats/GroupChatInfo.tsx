import { createUniqueId, Show } from 'solid-js';
import { Users } from '../../icons';
import type { GroupChatDetail } from '../types';
import { MaskedPhone } from '../MaskedPhone';
import {
  formatDateTime,
  formatDisappearing,
  groupTitle,
  initials,
  phoneLabel,
  ROLE_BADGE,
  ROLE_LABEL,
  whenLabel
} from './format';
import {
  CopyValue,
  INFO_CARD,
  INFO_CARD_TITLE,
  InfoProfile,
  InfoRows,
  ProfileFallback
} from './InfoRows';

/**
 * The open group: photo, name, your role and its community, then the description, details and
 * settings. `failed`: the details failed and nothing is cached.
 */
export default function GroupChatInfo(props: {
  detail: GroupChatDetail | null;
  failed: boolean;
  /** The community this group belongs to; `listed` when it can open in this pane. */
  parent: { name: string; listed: boolean } | null;
  onOpenParent: () => void;
}) {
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
        const title = () => groupTitle(d());
        const members = () => d().participants.length;
        return (
          <div class="grid gap-3 p-4 content-start">
            <InfoProfile
              chat={{ accountId: d().account_id, jid: d().jid }}
              title={title()}
              subtitle={`Group · ${members()} member${members() === 1 ? '' : 's'}`}
              fallback={<ProfileFallback>{initials(title())}</ProfileFallback>}
            >
              <Show
                when={!d().left_at}
                fallback={<span class={ROLE_BADGE.left}>You left this group</span>}
              >
                <Show
                  when={d().self_role}
                  fallback={<span class={ROLE_BADGE.left}>You are not a member</span>}
                >
                  {(role) => (
                    <Show when={role() !== 'member'}>
                      <span class={ROLE_BADGE[role()]}>
                        You are {ROLE_LABEL[role()].toLowerCase()}
                      </span>
                    </Show>
                  )}
                </Show>
              </Show>
              <Show when={props.parent}>
                {(p) => (
                  <button
                    type="button"
                    class="h-6 max-w-full px-2! gap-1.5! rounded-md! border-none! bg-info-dim! text-info! text-[11px]! font-bold! inline-flex items-center hover:underline disabled:no-underline disabled:cursor-default cursor-pointer outline-none focus-visible:ring-2 focus-visible:ring-accent/70"
                    disabled={!p().listed}
                    title={p().listed ? 'Open the community in this pane' : undefined}
                    onClick={props.onOpenParent}
                  >
                    <Users size={12} class="shrink-0" />
                    <span class="truncate">{p().name}</span>
                  </button>
                )}
              </Show>
            </InfoProfile>

            <section class={INFO_CARD} aria-labelledby={`${id}-description`}>
              <h3 id={`${id}-description`} class={INFO_CARD_TITLE}>
                Description
              </h3>
              <Show
                when={d().description?.trim()}
                fallback={<p class="py-1 text-xs text-text-muted">No description</p>}
              >
                <p class="py-1 text-[13px] leading-[19px] text-text-main whitespace-pre-wrap break-words">
                  {d().description}
                </p>
              </Show>
              <Show when={d().description_owner || d().description_time}>
                <p class="mt-1.5 text-[11px] text-text-muted">
                  Set
                  <Show when={d().description_owner}>
                    {' by '}
                    {person(d().description_owner_name, null, d().description_owner)}
                  </Show>
                  <Show when={d().description_time}>{(t) => <> on {formatDateTime(t())}</>}</Show>
                </p>
              </Show>
            </section>

            <section class={INFO_CARD} aria-labelledby={`${id}-details`}>
              <h3 id={`${id}-details`} class={INFO_CARD_TITLE}>
                Details
              </h3>
              <InfoRows
                rows={[
                  ['Group ID', <CopyValue value={d().jid} label="Copy group ID" />],
                  [
                    'Created by',
                    person(d().creator_name, d().creator_phone, d().creator) ?? 'Unknown'
                  ],
                  ['Created', d().creation_time ? formatDateTime(d().creation_time!) : 'Unknown']
                ]}
              />
            </section>

            <section class={INFO_CARD} aria-labelledby={`${id}-settings`}>
              <h3 id={`${id}-settings`} class={INFO_CARD_TITLE}>
                Settings
              </h3>
              <InfoRows
                rows={[
                  ['Send messages', d().is_announcement ? 'Only admins' : 'Everyone'],
                  ['Edit group info', d().is_locked ? 'Only admins' : 'Everyone'],
                  ['Disappearing messages', formatDisappearing(d().ephemeral_secs)]
                ]}
              />
            </section>

            <Show when={d().metadata_fetched_at}>
              {(t) => (
                <p class="px-1 text-[11px] text-text-muted">
                  Updated {whenLabel(t())}.
                  {d().connected
                    ? ''
                    : ` ${d().account_id} is offline, so this may be out of date.`}
                </p>
              )}
            </Show>
          </div>
        );
      }}
    </Show>
  );
}
