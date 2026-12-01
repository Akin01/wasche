import { createMemo, For, Show } from 'solid-js';
import { groupChatDetailError } from '../store';
import type { GroupChatDetail, GroupParticipant } from '../types';
import { MaskedPhone } from '../MaskedPhone';
import { initials, phoneLabel, ROLE_BADGE, ROLE_LABEL } from './format';

/** Members table: owner and admins first (server order), filterable by name or number. */
export default function GroupChatMembers(props: {
  detail: GroupChatDetail | null;
  filter: string;
}) {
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

  return (
    <Show
      when={props.detail}
      fallback={
        <p class="flex-1 py-10 text-center text-xs text-text-muted" role="status">
          {groupChatDetailError()
            ? 'Members are unavailable until the details load.'
            : 'Loading members…'}
        </p>
      }
    >
      {(detail) => (
        <>
          {/* `isolate`: keeps hover transitions elsewhere from re-recording every row's paint. */}
          <div class="isolate flex-1 min-h-0 overflow-y-auto">
            <table class="w-full table-fixed text-left border-collapse">
              <thead class="sticky top-0 z-10 bg-card max-[900px]:sr-only">
                <tr>
                  <th class="px-5 py-2.5 text-[11px] font-bold uppercase tracking-wide text-text-muted border-b border-border">
                    Member
                  </th>
                  <th class="w-40 px-5 py-2.5 text-[11px] font-bold uppercase tracking-wide text-text-muted border-b border-border text-right">
                    Role
                  </th>
                </tr>
              </thead>
              <tbody>
                <For
                  each={shown()}
                  fallback={
                    <tr>
                      <td colspan="2" class="px-5 py-10 text-center text-xs text-text-muted">
                        {detail().participants.length === 0
                          ? 'No members stored for this group yet.'
                          : `No members match “${props.filter.trim()}”.`}
                      </td>
                    </tr>
                  }
                >
                  {(p) => {
                    const label = name(p);
                    const named = p.is_self || !!p.display_name;
                    const phoneLine = named && !!p.phone_number;
                    const jidLine = !jidIsPhone(p) && (named || !!p.phone_number);
                    return (
                      <tr class="border-b border-border hover:bg-white/[0.02]">
                        <td class="px-5 py-2.5 max-[900px]:px-3">
                          <div class="flex items-center gap-3 min-w-0">
                            <div
                              aria-hidden="true"
                              class="w-8 h-8 shrink-0 rounded-full bg-[#202c33] border border-border-light flex items-center justify-center text-[11px] font-bold text-[#d1d7db]"
                            >
                              {initials(label || p.phone_number || p.jid)}
                            </div>
                            <div class="min-w-0">
                              <p class="text-[13px] font-semibold text-text-main truncate leading-[18px]">
                                <Show
                                  when={label}
                                  fallback={
                                    <MaskedPhone value={phoneLabel(p.phone_number || p.jid)} />
                                  }
                                >
                                  {label}
                                </Show>
                              </p>
                              <Show when={phoneLine || jidLine}>
                                <p class="text-[11px] leading-[14px] text-text-muted truncate tabular-nums">
                                  <Show when={phoneLine}>
                                    <MaskedPhone value={phoneLabel(p.phone_number!)} />
                                  </Show>
                                  <Show when={jidLine}>
                                    <span class={phoneLine ? 'max-[900px]:hidden' : ''}>
                                      <Show when={phoneLine}>{' · '}</Show>
                                      <span class="font-mono">
                                        <MaskedPhone value={p.jid} />
                                      </span>
                                    </span>
                                  </Show>
                                </p>
                              </Show>
                            </div>
                          </div>
                        </td>
                        <td class="w-40 px-5 py-2.5 max-[900px]:px-3 max-[900px]:w-28 text-right">
                          <div class="flex items-center justify-end gap-1.5 flex-wrap">
                            <Show when={p.is_self}>
                              <span class={ROLE_BADGE.you}>You</span>
                            </Show>
                            <Show when={!(p.is_self && p.role === 'member')}>
                              <span class={ROLE_BADGE[p.role]}>{ROLE_LABEL[p.role]}</span>
                            </Show>
                          </div>
                        </td>
                      </tr>
                    );
                  }}
                </For>
              </tbody>
            </table>
          </div>
          <div class="max-[900px]:hidden flex items-center justify-between gap-3 px-5 py-3 border-t border-border text-[11px] text-text-muted">
            <span class="tabular-nums">
              <Show when={props.filter.trim()}>
                {shown().length} of {detail().participants.length} members
              </Show>
            </span>
            <span class="max-[1180px]:hidden">Select a masked number to reveal it</span>
          </div>
        </>
      )}
    </Show>
  );
}
