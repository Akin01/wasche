import { createUniqueId, For, Show } from 'solid-js';
import { Users } from '../../icons';
import { openContacts, type ChatRef } from '../store';
import type { PersonalChatDetail } from '../types';
import { MaskedPhone } from '../MaskedPhone';
import { groupChipStyle } from '../groups';
import { formatDateTime } from './format';
import { INFO_CARD, INFO_CARD_TITLE, InfoRows } from './InfoRows';

/** Who the open personal chat is with: name, number, contact groups and stored history. */
export default function PersonalChatInfo(props: {
  chat: ChatRef;
  detail: PersonalChatDetail | null;
  /** From the chat list while the details load. */
  name: string | null;
  phone: string | null;
  /** The details failed to load and nothing is cached. */
  failed: boolean;
}) {
  const id = createUniqueId();
  /** The Contacts search that finds this person: their number's digits, else their name. */
  const contactQuery = () => props.phone?.replace(/\D/g, '') || props.name?.trim() || '';

  return (
    <Show
      when={props.detail}
      fallback={
        <p class="py-10 text-center text-xs text-text-muted" role="status">
          {props.failed
            ? 'Contact details are unavailable until they load.'
            : 'Loading contact details…'}
        </p>
      }
    >
      {(d) => (
        <div class="grid gap-3 p-4 content-start">
          <section class={INFO_CARD} aria-labelledby={`${id}-contact`}>
            <div class="flex items-center justify-between gap-3">
              <h3 id={`${id}-contact`} class={`${INFO_CARD_TITLE} mb-0!`}>
                Contact
              </h3>
              <button
                type="button"
                class="btn-secondary h-8 px-3 text-xs font-medium rounded-lg cursor-pointer inline-flex items-center gap-1.5 disabled:opacity-50 disabled:cursor-not-allowed"
                disabled={!contactQuery()}
                title={
                  contactQuery()
                    ? 'Search for this person on the Contacts page'
                    : "WhatsApp hasn't shared this person's number yet"
                }
                onClick={() => openContacts(contactQuery())}
              >
                <Users size={13} />
                Open in Contacts
              </button>
            </div>
            <InfoRows
              rows={[
                ['Name', d().name?.trim() || <span class="text-text-muted">No name saved</span>],
                [
                  'Phone number',
                  props.phone ? (
                    <MaskedPhone value={props.phone} />
                  ) : (
                    <span class="text-text-muted">Not known yet</span>
                  )
                ],
                [
                  'WhatsApp ID',
                  <span class="font-mono" title={d().jid}>
                    {d().jid}
                  </span>
                ],
                ['Linked number', d().account_id]
              ]}
            />
          </section>

          <section class={INFO_CARD} aria-labelledby={`${id}-groups`}>
            <h3 id={`${id}-groups`} class={INFO_CARD_TITLE}>
              Contact groups
            </h3>
            <Show
              when={d().contact_groups.length > 0}
              fallback={<p class="py-2.5 text-[13px] text-text-muted">Not in any contact group.</p>}
            >
              <ul class="flex flex-wrap gap-1.5 py-2" aria-label="Contact groups">
                <For each={d().contact_groups}>
                  {(g) => (
                    <li>
                      <button
                        type="button"
                        class="h-6 px-2! gap-0! rounded-md! text-[11px]! font-medium flex items-center min-w-0 max-w-full cursor-pointer outline-none focus-visible:ring-2 focus-visible:ring-accent/70"
                        style={groupChipStyle(g)}
                        title={`Show ${g.name} on the Contacts page`}
                        onClick={() => openContacts('', g.id)}
                      >
                        <span class="truncate">{g.name}</span>
                      </button>
                    </li>
                  )}
                </For>
              </ul>
            </Show>
          </section>

          <section class={INFO_CARD} aria-labelledby={`${id}-history`}>
            <h3 id={`${id}-history`} class={INFO_CARD_TITLE}>
              Stored history
            </h3>
            <InfoRows
              rows={[
                ['Messages stored', String(d().message_count)],
                [
                  'Last message',
                  d().last_message_at
                    ? formatDateTime(Math.floor(d().last_message_at! / 1000))
                    : 'None yet'
                ]
              ]}
            />
          </section>

          <Show when={!d().connected}>
            <p class="text-[11px] text-text-muted">
              {props.chat.accountId} is offline, showing stored details.
            </p>
          </Show>
        </div>
      )}
    </Show>
  );
}
