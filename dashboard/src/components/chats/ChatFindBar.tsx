import { createEffect, createSignal, createUniqueId, For, onSettled, Show } from 'solid-js';
import { ChevronDown, RefreshCw, Search, X } from '../../icons';
import { searchChatMessages, type ChatSession } from '../store';
import type { ChatSearchHit } from '../types';
import TipButton from '../TipButton';
import { dayLabel, formatTime } from './format';
import { SEARCH_DEBOUNCE_MS, Snippet } from './MessageSearchResults';

/**
 * Search in one pane's chat: a bar under the pane header with the search field, a match counter,
 * older and newer, and close. Matches come newest first; stepping through them jumps the pane to
 * each one (centred, flashed, its words marked) and pages in more matches past the last loaded.
 * While the field has focus, a list of the matches drops over the top of the messages.
 */
export default function ChatFindBar(props: {
  id: string;
  session: ChatSession;
  /** Classes of the pane header's icon buttons, so the bar's buttons match them. */
  buttonClass: string;
  /** Who an incoming match is from when the daemon does not know the sender's name. */
  senderFallback: string;
  inputRef: (el: HTMLInputElement) => void;
  onClose: () => void;
}) {
  const listId = createUniqueId();
  const [query, setQuery] = createSignal('');
  const [hits, setHits] = createSignal<ChatSearchHit[]>([]);
  const [hasMore, setHasMore] = createSignal(false);
  const [loading, setLoading] = createSignal<'first' | 'more' | null>(null);
  const [error, setError] = createSignal<string | null>(null);
  /** The match shown in the chat, an index into `hits`; -1 before the first step. */
  const [current, setCurrent] = createSignal(-1);
  const [listOpen, setListOpen] = createSignal(false);
  const [focusWithin, setFocusWithin] = createSignal(false);
  // Signal reads lag writes until the flush, so stepping right after a page landed reads these.
  let loaded: ChatSearchHit[] = [];
  let more = false;
  let at = -1;
  /** The text the loaded matches are for. */
  let searched = '';
  let controller: AbortController | null = null;
  let root: HTMLDivElement | undefined;
  let input: HTMLInputElement | undefined;
  let list: HTMLUListElement | undefined;

  const trimmed = () => query().trim();
  const active = () => trimmed().length >= 2;

  const setCurrentAt = (i: number) => {
    at = i;
    setCurrent(i);
  };

  /** Loads a page of matches; true once it landed and is still the latest request. */
  const search = async (q: string, offset: number): Promise<boolean> => {
    controller?.abort();
    const request = new AbortController();
    controller = request;
    setLoading(offset === 0 ? 'first' : 'more');
    try {
      const page = await searchChatMessages(
        { q, offset, chat: props.session.ref, sort: 'recent' },
        request.signal
      );
      if (controller !== request) return false;
      loaded = offset === 0 ? page.hits : [...loaded, ...page.hits];
      more = page.hasMore;
      searched = q;
      setHits(loaded);
      setHasMore(more);
      setError(null);
      return true;
    } catch (e: unknown) {
      if (controller !== request) return false;
      setError(e instanceof Error ? e.message : String(e));
      return false;
    } finally {
      if (controller === request) {
        controller = null;
        setLoading(null);
      }
    }
  };

  // A new search text starts over, a moment after typing stops; a keystroke cancels the request
  // the previous one started.
  createEffect(trimmed, (q) => {
    setCurrentAt(-1);
    if (q.length < 2) {
      loaded = [];
      more = false;
      searched = '';
      setHits([]);
      setHasMore(false);
      setError(null);
      setLoading(null);
      return;
    }
    setLoading('first');
    const timer = window.setTimeout(() => search(q, 0), SEARCH_DEBOUNCE_MS);
    return () => {
      window.clearTimeout(timer);
      controller?.abort();
      controller = null;
    };
  });

  onSettled(() => {
    input?.focus({ preventScroll: true });
  });

  /** Shows match `i` in the chat, loading the next page when `i` is past the loaded ones. */
  const show = async (i: number) => {
    if (i < 0 || loading() === 'first') return;
    if (i >= loaded.length) {
      if (!more || loading()) return;
      if (!(await search(searched, loaded.length)) || i >= loaded.length) return;
    }
    setCurrentAt(i);
    setListOpen(false);
    props.session.jumpToMessage(loaded[i].message_id, searched);
  };
  const older = () => show(at + 1);
  const newer = () => show(Math.max(at - 1, 0));
  const canOlder = () => loading() !== 'first' && (current() + 1 < hits().length || hasMore());
  const canNewer = () => loading() !== 'first' && current() > 0;

  const counter = () => {
    if (!active()) return '';
    const total = `${hits().length}${hasMore() ? '+' : ''}`;
    return `${current() + 1} / ${total}`;
  };

  const hitButtons = () => [
    ...(list?.querySelectorAll<HTMLButtonElement>('button[data-hit]') ?? [])
  ];

  const onInputKeyDown = (e: KeyboardEvent) => {
    switch (e.key) {
      case 'Enter':
        if (e.shiftKey) newer();
        else older();
        break;
      case 'ArrowDown': {
        if (hits().length === 0) return;
        setListOpen(true);
        // The list renders on open; focus the shown match, else the newest.
        requestAnimationFrame(() => {
          const buttons = hitButtons();
          (buttons[Math.max(at, 0)] ?? buttons[0])?.focus();
        });
        break;
      }
      case 'Escape':
        props.onClose();
        break;
      default:
        return;
    }
    e.preventDefault();
  };

  const backToInput = () => input?.focus({ preventScroll: true });

  const onHitKeyDown = (e: KeyboardEvent, i: number) => {
    const buttons = hitButtons();
    switch (e.key) {
      case 'ArrowDown':
        buttons[i + 1]?.focus();
        break;
      case 'ArrowUp':
        if (i === 0) backToInput();
        else buttons[i - 1]?.focus();
        break;
      case 'Enter':
        backToInput();
        show(i);
        break;
      case 'Escape':
        setListOpen(false);
        backToInput();
        break;
      default:
        return;
    }
    e.preventDefault();
  };

  const dropdownShown = () => focusWithin() && listOpen() && active();

  return (
    // Not positioned: the list drops from below the bar over the pane's messages, and its
    // height is a share of theirs.
    <div
      ref={root}
      id={props.id}
      role="search"
      aria-label="Search in this chat"
      class="shrink-0"
      onFocusIn={() => setFocusWithin(true)}
      onFocusOut={(e) => {
        const next = e.relatedTarget;
        if (!(next instanceof Node) || !root?.contains(next)) setFocusWithin(false);
      }}
    >
      <div class="flex items-center gap-1 pl-3 pr-2.5 py-1.5 max-[900px]:px-3 border-b border-border">
        <div class="search-input-wrap flex-1 min-w-0">
          <Search size={14} class="search-icon" />
          <input
            ref={(el) => {
              input = el;
              props.inputRef(el);
            }}
            type="text"
            enterkeyhint="search"
            autocomplete="off"
            spellcheck={false}
            placeholder="Search messages"
            aria-label="Search in this chat"
            aria-controls={listId}
            aria-expanded={dropdownShown() ? 'true' : 'false'}
            aria-keyshortcuts="Enter Shift+Enter ArrowDown Escape"
            class="search-input w-full!"
            value={query()}
            onInput={(e) => {
              setQuery(e.currentTarget.value);
              setListOpen(true);
            }}
            onClick={() => setListOpen(true)}
            onKeyDown={onInputKeyDown}
          />
        </div>
        <span
          aria-live="polite"
          class={`shrink-0 min-w-14 px-1 text-center text-[11px] leading-4 tabular-nums ${
            error() ? 'text-danger' : 'text-text-muted'
          }`}
        >
          <Show when={active()}>
            <Show
              when={loading() !== 'first'}
              fallback={
                <>
                  <RefreshCw size={12} class="inline animate-spin" aria-hidden="true" />
                  <span class="sr-only">Searching</span>
                </>
              }
            >
              <Show when={!error()} fallback="Failed">
                <span aria-label={`Match ${counter()}`}>{counter()}</span>
              </Show>
            </Show>
          </Show>
        </span>
        <TipButton
          placement="bottom"
          class={props.buttonClass}
          aria-label="Older match"
          aria-disabled={canOlder() ? undefined : 'true'}
          aria-keyshortcuts="Enter"
          tip="Older match (Enter)"
          onClick={() => canOlder() && older()}
        >
          <ChevronDown size={16} class="rotate-180" />
        </TipButton>
        <TipButton
          placement="bottom"
          class={props.buttonClass}
          aria-label="Newer match"
          aria-disabled={canNewer() ? undefined : 'true'}
          aria-keyshortcuts="Shift+Enter"
          tip="Newer match (Shift+Enter)"
          onClick={() => canNewer() && newer()}
        >
          <ChevronDown size={16} />
        </TipButton>
        <TipButton
          placement="bottom"
          class={props.buttonClass}
          aria-label="Close search"
          aria-keyshortcuts="Escape"
          tip="Close search (Esc)"
          onClick={props.onClose}
        >
          <X size={16} />
        </TipButton>
      </div>

      {/* Elevated over the messages it covers, so it reads as part of the bar. */}
      <div
        id={listId}
        hidden={!dropdownShown()}
        class="absolute inset-x-0 z-20 max-h-[45%] overflow-y-auto overscroll-contain bg-sidebar border-b border-border-light shadow-[0_16px_24px_-16px_rgba(0,0,0,0.6)]"
      >
        <Show when={hits().length > 0}>
          <ul
            ref={list}
            aria-label={`Messages matching “${trimmed()}”, newest first`}
            class={`py-1 transition-opacity ${loading() === 'first' ? 'opacity-60' : ''}`}
          >
            <For each={hits()} keyed={(h) => h.row_id}>
              {(hit, i) => (
                <li>
                  <button
                    type="button"
                    data-hit
                    aria-current={current() === i() ? 'true' : undefined}
                    class={`w-full h-auto! flex! flex-col! items-stretch! gap-0.5! px-3! py-1.5! rounded-none! border-none! text-left whitespace-normal! font-normal! cursor-pointer outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-accent/70 ${
                      current() === i()
                        ? 'bg-[#202c33]! hover:bg-[#2a3942]!'
                        : 'bg-transparent! hover:bg-[#202c33]!'
                    }`}
                    onClick={() => {
                      backToInput();
                      show(i());
                    }}
                    onKeyDown={(e) => onHitKeyDown(e, i())}
                  >
                    <span class="flex items-baseline gap-2 min-w-0">
                      <span class="flex-1 min-w-0 truncate text-xs font-semibold text-text-main">
                        {hit().from_me ? 'You' : hit().sender_name || props.senderFallback}
                      </span>
                      <time
                        datetime={new Date(hit().timestamp_ms).toISOString()}
                        class="shrink-0 tabular-nums text-[11px] text-text-muted"
                      >
                        {dayLabel(hit().timestamp_ms)}, {formatTime(hit().timestamp_ms)}
                      </time>
                    </span>
                    <span class="text-xs leading-4 text-[#d1d7db] line-clamp-2 break-words">
                      <Snippet text={hit().snippet} />
                    </span>
                  </button>
                </li>
              )}
            </For>
          </ul>
          <Show when={hasMore()}>
            <div class="px-3 pb-2">
              <button
                type="button"
                class="btn-secondary h-8 px-3 text-xs font-medium rounded-lg cursor-pointer disabled:opacity-60 disabled:cursor-not-allowed"
                disabled={loading() !== null}
                onClick={() => search(searched, loaded.length)}
              >
                <Show when={loading() === 'more'}>
                  <RefreshCw size={12} class="animate-spin" />
                </Show>
                Load more matches
              </button>
            </div>
          </Show>
        </Show>
        <Show when={hits().length === 0}>
          <Show
            when={loading() === null}
            fallback={
              <p role="status" class="px-3 py-2.5 text-xs text-text-muted">
                Searching messages…
              </p>
            }
          >
            <Show
              when={error()}
              fallback={<p class="px-3 py-2.5 text-xs text-text-muted">No messages match</p>}
            >
              {(message) => (
                <p role="alert" class="px-3 py-2.5 text-xs text-danger">
                  Could not search: {message()}
                </p>
              )}
            </Show>
          </Show>
        </Show>
      </div>
    </div>
  );
}
