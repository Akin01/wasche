import { createMemo, createUniqueId, For, Show } from 'solid-js';
import { User } from '../../icons';
import type { GroupChatDetail, GroupParticipant } from '../types';
import { MaskedPhone } from '../MaskedPhone';
import { initials, phoneLabel, ROLE_BADGE, ROLE_LABEL, senderColor } from './format';

/**
 * Members in two sections: the owner and admins, then everyone else with you first. Filterable by
 * name or number; only roles worth noticing (owner, admin, you) get a badge.
 */
export default function GroupChatMembers(props: {
  detail: GroupChatDetail | null;
  filter: string;
  /** The details failed to load and nothing is cached. */
  failed: boolean;
}) {
  const id = createUniqueId();
  const name = (p: GroupParticipant) =>
    p.is_self
      ? (props.detail?.account_id ?? null)
      : p.display_name || (p.phone_number ? null : p.jid.split('@')[0]);
  /** The JID is the phone number with a domain: showing both says the same thing twice. */
  const jidIsPhone = (p: GroupParticipant) =>
    !!p.phone_number &&
    p.jid.split('@')[0].replace(/\D/g, '') === p.phone_number.replace(/\D/g, '');

  const shown = createMemo(() => {
    const all = props.detail?.participants ?? [];
    const q = props.filter.trim().toLowerCase();
    if (!q) return all;
    const digits = q.replace(/\D/g, '');
    return all.filter(
      (p) =>
        (name(p) || '').toLowerCase().includes(q) ||
        p.jid.toLowerCase().includes(q) ||
        (digits.length > 0 && (p.phone_number || '').replace(/\D/g, '').includes(digits))
    );
  });
  const sections = createMemo(() => {
    const admins: GroupParticipant[] = [];
    const members: GroupParticipant[] = [];
    for (const p of shown()) {
      if (p.role === 'superadmin') admins.unshift(p);
      else if (p.role === 'admin') admins.push(p);
      else if (p.is_self) members.unshift(p);
      else members.push(p);
    }
    return [
      { key: 'admins', title: 'Admins', people: admins },
      { key: 'members', title: 'Members', people: members }
    ].filter((s) => s.people.length > 0);
  });

  return (
    <Show
      when={props.detail}
      fallback={
        <p class="flex-1 py-10 text-center text-xs text-text-muted" role="status">
          {props.failed ? 'Members are unavailable until the details load.' : 'Loading members…'}
        </p>
      }
    >
      {(detail) => (
        // `isolate`: keeps hover transitions elsewhere from re-recording every row's paint.
        <div class="isolate flex-1 min-h-0 overflow-y-auto pb-2">
          <For
            each={sections()}
            keyed={(s) => s.key}
            fallback={
              <p class="px-4 py-10 text-center text-xs text-text-muted" role="status">
                {detail().participants.length === 0
                  ? 'No members stored for this group yet.'
                  : `No members match “${props.filter.trim()}”.`}
              </p>
            }
          >
            {(section) => (
              <section aria-labelledby={`${id}-${section().key}`}>
                <h4
                  id={`${id}-${section().key}`}
                  class="sticky top-0 z-10 flex items-baseline gap-1.5 px-4 pt-3 pb-1.5 bg-sidebar text-[11px] font-bold uppercase tracking-wide text-text-muted"
                >
                  {section().title}
                  <span class="font-semibold tabular-nums normal-case tracking-normal">
                    {section().people.length}
                  </span>
                </h4>
                <ul>
                  <For each={section().people} keyed={(p) => p.jid}>
                    {(p) => {
                      const label = () => name(p());
                      const named = () => p().is_self || !!p().display_name;
                      const phoneLine = () => named() && !!p().phone_number;
                      const jidLine = () => !jidIsPhone(p()) && (named() || !!p().phone_number);
                      /** Initials from words that start with a letter: "4R" or "#" read as noise. */
                      const letters = () => {
                        const words = (label() ?? '')
                          .split(/[^\p{L}\p{N}]+/u)
                          .filter((w) => /^\p{L}/u.test(w));
                        if (words.length === 0) return null;
                        return initials(words.slice(0, 2).join(' '));
                      };
                      return (
                        <li class="flex items-center gap-3 px-4 py-2 hover:bg-white/[0.03]">
                          <div
                            aria-hidden="true"
                            class={[
                              'w-9 h-9 shrink-0 rounded-full bg-current/12 flex items-center justify-center text-xs font-bold',
                              senderColor(p().jid)
                            ]}
                          >
                            <Show when={letters()} fallback={<User size={16} />}>
                              {letters()}
                            </Show>
                          </div>
                          <div class="flex-1 min-w-0">
                            <p class="text-[13px] font-medium text-text-main truncate leading-[18px]">
                              <Show
                                when={label()}
                                fallback={
                                  <MaskedPhone value={phoneLabel(p().phone_number || p().jid)} />
                                }
                              >
                                {label()}
                              </Show>
                            </p>
                            <Show when={phoneLine() || jidLine()}>
                              <p class="text-[11px] leading-[14px] text-text-muted truncate tabular-nums">
                                <Show when={phoneLine()}>
                                  <MaskedPhone value={phoneLabel(p().phone_number!)} />
                                </Show>
                                <Show when={jidLine()}>
                                  <Show when={phoneLine()}>{' · '}</Show>
                                  <span class="font-mono">
                                    <MaskedPhone value={p().jid} />
                                  </span>
                                </Show>
                              </p>
                            </Show>
                          </div>
                          <Show when={p().is_self || p().role !== 'member'}>
                            <div class="flex items-center gap-1 shrink-0">
                              <Show when={p().is_self}>
                                <span class={ROLE_BADGE.you}>You</span>
                              </Show>
                              <Show when={p().role !== 'member'}>
                                <span class={ROLE_BADGE[p().role]}>{ROLE_LABEL[p().role]}</span>
                              </Show>
                            </div>
                          </Show>
                        </li>
                      );
                    }}
                  </For>
                </ul>
              </section>
            )}
          </For>
        </div>
      )}
    </Show>
  );
}
