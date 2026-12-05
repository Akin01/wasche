import { createEffect, createSignal, For, Show } from 'solid-js';
import { RefreshCw, User, Users } from '../../icons';
import { groupChats, openChat, personalChats, searchChatMessages } from '../store';
import type { Chat, ChatKind, ChatSearchHit } from '../types';
import { phoneText } from '../MaskedPhone';
import { groupTitle, listTime, personalTitle, phoneLabel } from './format';
import ChatAvatar from './ChatAvatar';
import { ChatIcon, wantsSplit } from './ChatTree';

/** Waits this long after the last keystroke before searching, so typing sends one request. */
export const SEARCH_DEBOUNCE_MS = 250;

/** A snippet's text with the matched terms (between U+0002 and U+0003) marked. */
export function Snippet(props: { text: string }) {
  const parts = () =>
    props.text.split('\u0002').flatMap((chunk, i) => {
      if (i === 0) return [{ text: chunk, match: false }];
      const [match, rest = ''] = chunk.split('\u0003');
      return [
        { text: match, match: true },
        { text: rest, match: false }
      ];
    });
  return (
    <For each={parts()}>
      {(part) =>
        part.match ? (
          <mark class="bg-accent-dim text-text-main font-semibold rounded-sm">{part.text}</mark>
        ) : (
          part.text
        )
      }
    </For>
  );
}

/**
 * Stored messages matching the chat list's filter, under the matching chats. Searches the shown
 * kind once the filter has two characters, a moment after typing stops, and cancels a request
 * the next keystroke made stale. A hit opens its chat at the message (Ctrl or Cmd: in a new
 * pane), like a chat row.
 */
export default function MessageSearchResults(props: {
  /** The trimmed filter, two characters or more. */
  query: string;
  kind: ChatKind;
  /** Escape in the results: clear the filter and go back to it. */
  onEscape: () => void;
}) {
  const [hits, setHits] = createSignal<ChatSearchHit[]>([]);
  const [hasMore, setHasMore] = createSignal(false);
  const [loading, setLoading] = createSignal<'first' | 'more' | null>(null);
  const [error, setError] = createSignal<string | null>(null);
  let controller: AbortController | null = null;
  let list: HTMLUListElement | undefined;

  const search = async (q: string, kind: ChatKind, offset: number) => {
    controller?.abort();
    const request = new AbortController();
    controller = request;
    setLoading(offset === 0 ? 'first' : 'more');
    try {
      const page = await searchChatMessages({ q, kind, offset }, request.signal);
      if (controller !== request) return;
      setHits((prev) => (offset === 0 ? page.hits : [...prev, ...page.hits]));
      setHasMore(page.hasMore);
      setError(null);
    } catch (e: unknown) {
      if (controller !== request) return;
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      if (controller === request) {
        controller = null;
        setLoading(null);
      }
    }
  };

  createEffect(
    () => [props.query, props.kind] as const,
    ([q, kind]) => {
      setLoading('first');
      const timer = window.setTimeout(() => search(q, kind, 0), SEARCH_DEBOUNCE_MS);
      return () => {
        window.clearTimeout(timer);
        controller?.abort();
        controller = null;
      };
    }
  );

  const listedChat = (hit: ChatSearchHit): Chat | undefined =>
    (hit.chat_kind === 'group' ? groupChats() : personalChats()).find(
      (c: Chat) => c.account_id === hit.account_id && c.jid === hit.chat_jid
    );

  /** The name the chat lists use, else the daemon's, else the number. */
  const title = (hit: ChatSearchHit) => {
    const chat = listedChat(hit);
    if (chat) return chat.kind === 'group' ? groupTitle(chat) : personalTitle(chat);
    return hit.chat_title || phoneText(phoneLabel(hit.chat_jid.split('@')[0]));
  };

  const open = (hit: ChatSearchHit, split: boolean) =>
    openChat(
      { accountId: hit.account_id, jid: hit.chat_jid },
      { side: split ? 'right' : 'replace', messageId: hit.message_id }
    );

  const onKeyDown = (e: KeyboardEvent, hit: ChatSearchHit) => {
    const buttons = [...(list?.querySelectorAll<HTMLButtonElement>('button[data-hit]') ?? [])];
    const at = buttons.indexOf(e.currentTarget as HTMLButtonElement);
    switch (e.key) {
      case 'ArrowDown':
        buttons[at + 1]?.focus();
        break;
      case 'ArrowUp':
        buttons[at - 1]?.focus();
        break;
      case 'Enter':
        open(hit, wantsSplit(e));
        break;
      case 'Escape':
        props.onEscape();
        break;
      default:
        return;
    }
    e.preventDefault();
  };

  return (
    <section aria-label="Messages" class="mt-3 pt-2.5 border-t border-border">
      <h3 class="px-2 mb-1 text-[11px] leading-4 font-bold text-text-muted">Messages</h3>
      <Show when={hits().length > 0}>
        <ul
          ref={list}
          class={['space-y-0.5 transition-opacity', { 'opacity-60': loading() === 'first' }]}
          aria-label={`Messages matching “${props.query}”`}
        >
          <For each={hits()} keyed={(h) => `${h.account_id}\n${h.chat_jid}\n${h.row_id}`}>
            {(hit) => {
              const ref = () => ({ accountId: hit().account_id, jid: hit().chat_jid });
              const sender = () => (hit().from_me ? 'You' : hit().sender_name);
              return (
                <li>
                  <button
                    type="button"
                    data-hit
                    aria-keyshortcuts="Control+Enter Meta+Enter"
                    title="Open the chat at this message (Ctrl or Cmd+click: in a new pane)"
                    class="w-full h-auto flex items-start gap-2 px-2 py-1.5 rounded-lg border-none bg-transparent hover:bg-surface text-left whitespace-normal font-normal outline-none focus-visible:ring-2 focus-visible:ring-accent/70"
                    onClick={(e) => open(hit(), wantsSplit(e))}
                    onKeyDown={(e) => onKeyDown(e, hit())}
                  >
                    <span class="w-6 h-6 mt-px shrink-0 flex items-center justify-center">
                      <ChatAvatar
                        chat={ref()}
                        size={24}
                        fallback={
                          <Show
                            when={listedChat(hit())}
                            fallback={
                              hit().chat_kind === 'group' ? (
                                <Users size={13} class="text-text-muted" />
                              ) : (
                                <User size={13} class="text-text-muted" />
                              )
                            }
                          >
                            {(chat) => <ChatIcon chat={chat()} selected={false} />}
                          </Show>
                        }
                      />
                    </span>
                    <span class="flex-1 min-w-0 flex flex-col gap-0.5">
                      <span class="flex items-baseline gap-2 min-w-0">
                        <span class="flex-1 min-w-0 truncate text-xs font-semibold text-text-main">
                          {title(hit())}
                        </span>
                        <time
                          datetime={new Date(hit().timestamp_ms).toISOString()}
                          class="shrink-0 tabular-nums text-[11px] text-text-muted"
                        >
                          {listTime(hit().timestamp_ms)}
                        </time>
                      </span>
                      <span class="text-xs leading-4 text-text-secondary line-clamp-2 break-words">
                        <Show when={sender()}>
                          {(name) => <span class="text-text-muted">{name()}: </span>}
                        </Show>
                        <Snippet text={hit().snippet} />
                      </span>
                    </span>
                  </button>
                </li>
              );
            }}
          </For>
        </ul>
      </Show>
      <Show when={loading() !== 'first'}>
        <Show when={error()}>
          {(message) => (
            <p role="alert" class="px-2 py-2 text-xs text-danger">
              Could not search messages: {message()}
            </p>
          )}
        </Show>
        <Show when={!error() && hits().length === 0}>
          <p class="px-2 py-2 text-xs text-text-muted">No messages match “{props.query}”.</p>
        </Show>
      </Show>
      <Show when={loading() === 'first'}>
        <p role="status" class="px-2 py-2 text-xs text-text-muted">
          Searching messages…
        </p>
      </Show>
      <Show when={hasMore() && loading() !== 'first'}>
        <button
          type="button"
          class="btn-secondary mt-1 mx-2 leading-(--text-xs--line-height) disabled:opacity-60"
          disabled={loading() === 'more'}
          onClick={() => search(props.query, props.kind, hits().length)}
        >
          <Show when={loading() === 'more'}>
            <RefreshCw size={12} class="animate-spin" />
          </Show>
          Load more messages
        </button>
      </Show>
    </section>
  );
}
