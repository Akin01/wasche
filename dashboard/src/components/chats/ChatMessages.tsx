import {
  createEffect,
  createMemo,
  createSignal,
  For,
  Match,
  onSettled,
  Show,
  Switch
} from 'solid-js';
import { dynamic, type JSX } from '@solidjs/web';
import {
  ArrowUp,
  Ban,
  ChevronDown,
  ExternalLink,
  FileText,
  Image as ImageIcon,
  MessagesSquare,
  Mic,
  Play,
  RefreshCw,
  Video
} from '../../icons';
import {
  accounts,
  chatKindOf,
  chatMediaUrl,
  type ChatRef,
  type ChatSession,
  type MessageScrollTarget,
  chatListEntry,
  chatReadBusy,
  firstUnreadMessage,
  markChatRead,
  switchView,
  unreadStartKnown
} from '../store';
import { getAccountStatusState, type ChatMessage, type LinkPreview } from '../types';
import { MaskedPhone, phoneText } from '../MaskedPhone';
import { dayLabel, formatTime, KIND_LABEL, phoneLabel, senderColor } from './format';
import MessageTicks from './MessageTicks';
import ChatMediaViewer from './ChatMediaViewer';
import MessageMenu, { deletedText, type MessageActions } from './MessageMenu';

const KIND_ICON = {
  image: ImageIcon,
  video: Video,
  audio: Mic,
  document: FileText,
  sticker: ImageIcon
};

/** Sender as shown on a bubble: the name, else the number, else the JID's user part. */
const senderName = (m: ChatMessage) =>
  m.sender_name || m.push_name || (m.sender_phone ? null : m.sender_jid?.split('@')[0]) || null;

/** What a row needs from the pane: where its media lives and what clicks on it do. */
interface RowActions extends MessageActions {
  chat: ChatRef;
  /** Group chats name the sender on incoming bubbles; a personal chat has one other person. */
  group: boolean;
  openMedia: (m: ChatMessage) => void;
  jumpTo: (messageId: string) => void;
  /** Status, receipts and HD file with the polled changes applied. */
  readState: (m: ChatMessage) => Pick<ChatMessage, 'status' | 'receipts' | 'hd'>;
}

const URL_PATTERN = /(https?:\/\/[^\s<>"]+[^\s<>".,:;'!?)\]}])/g;

/** Lower case without accents, as the search index compares words. */
const fold = (s: string) =>
  s
    .normalize('NFD')
    .replace(/\p{M}+/gu, '')
    .toLowerCase();

/** The words of a search, folded: each one marks the words of a message that start with it. */
function searchTerms(query: string): string[] {
  return [...new Set(fold(query).match(/[\p{L}\p{N}]+/gu) ?? [])];
}

const WORD_PATTERN = /[\p{L}\p{N}\p{M}]+/gu;

/** `text` cut into runs, the words starting with one of `terms` marked, as the search matched. */
function markedParts(text: string, terms: string[]): { text: string; match: boolean }[] {
  const parts: { text: string; match: boolean }[] = [];
  let last = 0;
  for (const word of text.matchAll(WORD_PATTERN)) {
    const folded = fold(word[0]);
    if (!terms.some((t) => folded.startsWith(t))) continue;
    if (word.index > last) parts.push({ text: text.slice(last, word.index), match: false });
    parts.push({ text: word[0], match: true });
    last = word.index + word[0].length;
  }
  if (last < text.length) parts.push({ text: text.slice(last), match: false });
  return parts;
}

/** Text with the words matching `terms` marked; plain text without terms. */
function Marked(props: { text: string; terms: string[] | null }): JSX.Element {
  return (
    <Show when={props.terms} fallback={props.text}>
      {(terms) => (
        <For each={markedParts(props.text, terms())}>
          {(part) =>
            part.match ? (
              <mark class="bg-accent-hover/25 text-inherit rounded-[3px] box-decoration-clone">
                {part.text}
              </mark>
            ) : (
              part.text
            )
          }
        </For>
      )}
    </Show>
  );
}

/**
 * Text with its web addresses as links that open in a new tab, and the words matching `terms`
 * (a search that jumped here) marked, links included.
 */
function Linkified(props: { text: string; terms: string[] | null }): JSX.Element {
  return (
    <For each={props.text.split(URL_PATTERN)}>
      {(part, i) => (
        // Odd pieces are the addresses. Read in JSX: an edit can move a piece to another index.
        <Show when={i() % 2 === 1} fallback={<Marked text={part} terms={props.terms} />}>
          <a
            href={part}
            target="_blank"
            rel="noopener noreferrer"
            class="text-info underline decoration-info/40 underline-offset-2 hover:decoration-info break-all"
          >
            <Marked text={part} terms={props.terms} />
          </a>
        </Show>
      )}
    </For>
  );
}

function QuotedBlock(props: { m: ChatMessage; onJump: () => void }) {
  const who = () =>
    props.m.quoted_sender_name ||
    (props.m.quoted_sender ? phoneText(phoneLabel(props.m.quoted_sender)) : 'Message');
  return (
    <button
      type="button"
      title="Go to the original message"
      class="pl-2 pr-2.5 py-[5px] rounded-md bg-surface hover:bg-surface-hover border-none w-full min-w-0 text-left outline-none focus-visible:ring-2 focus-visible:ring-accent/70"
      onClick={() => props.onJump()}
    >
      <span
        aria-hidden="true"
        class="w-[3px] self-stretch min-h-7 rounded-[2px] bg-accent shrink-0"
      />
      <span class="min-w-0 flex flex-col gap-px">
        <span
          class={[
            'text-[11px] leading-[14px] font-bold truncate',
            senderColor(props.m.quoted_sender || '')
          ]}
        >
          {who()}
        </span>
        <span class="text-xs leading-4 font-normal text-text-muted line-clamp-2 break-words">
          {props.m.quoted_body || 'Quoted message'}
        </span>
      </span>
    </button>
  );
}

/**
 * Photo, video or sticker preview; clicking a photo or video opens it full size. The embedded
 * thumbnail is a tiny placeholder that blurs when stretched, so the daemon serves the real
 * picture (a frame for videos). One fixed box holds the loading tile, the picture and the
 * failed tile, so a preview that finishes loading never moves the messages around it. Photos
 * and videos sent in HD carry the "HD" mark campaign previews use.
 */
function VisualPreview(props: { m: ChatMessage; actions: RowActions }) {
  const m = () => props.m;
  const src = () => chatMediaUrl(props.actions.chat, m().message_id, 'preview');
  const [state, setState] = createSignal<'loading' | 'loaded' | 'failed'>('loading');
  const sticker = () => m().kind === 'sticker';
  // A polled change can bring the HD file after the row loaded.
  const hd = () => !!props.actions.readState(m()).hd && !sticker();
  const hdLabel = () => (m().kind === 'video' ? 'HD video' : 'HD photo');
  const label = () => {
    const quality = hd() ? 'HD ' : '';
    return m().kind === 'video' ? `Play ${quality}video` : `Open ${quality}photo`;
  };
  const box = () =>
    sticker()
      ? 'w-28 h-28'
      : 'w-[260px] max-w-full aspect-[4/3] rounded-lg border border-border-light overflow-hidden bg-surface';
  const visual = () => (
    <span class={['relative block', box()]}>
      <Show when={state() !== 'loaded'}>
        <span
          class={[
            'absolute inset-0 flex items-center justify-center text-text-muted',
            { 'animate-pulse': state() === 'loading' }
          ]}
        >
          <Show when={m().kind === 'video'} fallback={<ImageIcon size={22} />}>
            <Video size={22} />
          </Show>
        </span>
      </Show>
      <Show when={state() !== 'failed'}>
        <img
          src={src()}
          alt={sticker() ? 'Sticker' : `${KIND_LABEL[m().kind] ?? 'Media'} preview`}
          loading="lazy"
          decoding="async"
          class={[
            'absolute inset-0 w-full h-full transition-opacity duration-150',
            sticker() ? 'object-contain' : 'object-cover',
            state() === 'loaded' ? 'opacity-100' : 'opacity-0'
          ]}
          onLoad={() => setState('loaded')}
          onError={() => setState('failed')}
        />
      </Show>
      <Show when={hd()}>
        <span
          role="img"
          aria-label={hdLabel()}
          title={hdLabel()}
          class="absolute top-1.5 left-1.5 z-10 px-1.5 h-4 rounded-[4px] bg-black/60 border border-white/30 text-[11px] font-bold text-white flex items-center"
        >
          HD
        </span>
      </Show>
    </span>
  );
  return (
    <Show when={!sticker()} fallback={<div class="self-start">{visual()}</div>}>
      <button
        type="button"
        aria-label={label()}
        title={label()}
        class="relative self-start max-w-full p-0 border-none bg-transparent rounded-lg outline-none focus-visible:ring-2 focus-visible:ring-accent/70 hover:brightness-110"
        onClick={() => props.actions.openMedia(m())}
      >
        {visual()}
        <Show when={m().kind === 'video'}>
          <span class="absolute inset-0 flex items-center justify-center pointer-events-none">
            <span class="w-10 h-10 rounded-full bg-black/55 flex items-center justify-center">
              <Play size={15} fill="currentColor" class="text-white ml-0.5" />
            </span>
          </span>
        </Show>
      </button>
    </Show>
  );
}

function MediaBlock(props: { m: ChatMessage; actions: RowActions }) {
  const label = () => KIND_LABEL[props.m.kind];
  const Icon = dynamic(() => KIND_ICON[props.m.kind as keyof typeof KIND_ICON] ?? FileText);
  const mediaUrl = () => chatMediaUrl(props.actions.chat, props.m.message_id, 'media');
  const chip = (
    <>
      <Icon size={11} class="shrink-0" />
      <span class="truncate">
        {label()}
        <Show when={props.m.kind === 'document' && props.m.file_name}>
          {' · '}
          {props.m.file_name}
        </Show>
      </span>
    </>
  );
  const chipClass =
    'self-start max-w-full inline-flex items-center gap-[5px] px-2 py-0.5 rounded-md bg-info-dim text-info text-[11px] leading-[14px] font-bold';
  return (
    <Switch>
      <Match when={props.m.kind === 'document'}>
        <a
          href={mediaUrl()}
          target="_blank"
          rel="noopener"
          title="Open the document"
          class={[chipClass, 'hover:brightness-125 focus-ring']}
        >
          {chip}
          <ExternalLink size={11} class="shrink-0" />
        </a>
        <Show when={props.m.thumbnail}>
          {(src) => (
            <img
              src={src()}
              alt="Document preview"
              loading="lazy"
              class="w-[260px] max-w-full aspect-[4/3] object-cover object-top rounded-lg border border-border-light"
            />
          )}
        </Show>
      </Match>
      <Match when={props.m.kind === 'audio'}>
        <span class={chipClass}>{chip}</span>
        {/* Nothing downloads until the reader presses play. */}
        <audio src={mediaUrl()} controls preload="none" class="w-[260px] max-w-full h-9" />
      </Match>
      <Match when={true}>
        <VisualPreview m={props.m} actions={props.actions} />
      </Match>
    </Switch>
  );
}

/** The preview card of a shared link; the whole card opens the link in a new tab. */
function LinkCard(props: { link: LinkPreview; m: ChatMessage; actions: RowActions }) {
  const host = () => {
    try {
      return new URL(props.link.url).hostname.replace(/^www\./, '');
    } catch {
      return props.link.url;
    }
  };
  const thumb = () =>
    props.link.thumbnail ??
    (props.link.remote_thumbnail
      ? chatMediaUrl(props.actions.chat, props.m.message_id, 'preview')
      : null);
  const [failedThumb, setFailedThumb] = createSignal<string | null>(null);
  return (
    <a
      href={props.link.url}
      target="_blank"
      rel="noopener noreferrer"
      class="flex gap-2.5 w-full min-w-0 p-1.5 rounded-md bg-surface hover:bg-surface-hover transition-colors no-underline focus-ring"
    >
      <Show when={thumb() && failedThumb() !== thumb() ? thumb() : null}>
        {(src) => (
          <img
            src={src()}
            alt=""
            loading="lazy"
            class="w-16 h-16 shrink-0 rounded object-cover bg-panel"
            onError={() => setFailedThumb(src())}
          />
        )}
      </Show>
      <span class="min-w-0 flex-1 flex flex-col justify-center gap-0.5 py-0.5">
        <Show when={props.link.title}>
          <span class="text-[13px] leading-[17px] font-semibold text-text-main line-clamp-2 break-words">
            {props.link.title}
          </span>
        </Show>
        <Show when={props.link.description}>
          <span class="text-xs leading-4 text-text-muted line-clamp-2 break-words">
            {props.link.description}
          </span>
        </Show>
        <span class="flex items-center gap-1 text-[11px] leading-[14px] text-info min-w-0">
          <ExternalLink size={10} class="shrink-0" />
          <span class="truncate">{host()}</span>
        </span>
      </span>
    </a>
  );
}

/** One emoji under a message: how many reacted with it and who. */
interface ReactionChip {
  emoji: string;
  names: string[];
  mine: boolean;
}

/**
 * Reactions per reacted-to message id, from the loaded rows (oldest first). Each sender keeps
 * only their latest reaction, and an empty one takes it back, as on WhatsApp. Reactions stored
 * after the loaded window show once the window reaches them.
 */
function reactionsByMessage(messages: ChatMessage[]): Map<string, ReactionChip[]> {
  const latest = new Map<string, Map<string, { emoji: string; name: string; mine: boolean }>>();
  for (const m of messages) {
    if (m.kind !== 'reaction' || !m.quoted_id) continue;
    const bySender = latest.get(m.quoted_id) ?? new Map();
    latest.set(m.quoted_id, bySender);
    const sender = m.from_me ? 'me' : m.sender_jid || m.push_name || '';
    if (!m.body) {
      bySender.delete(sender);
      continue;
    }
    bySender.set(sender, {
      emoji: m.body,
      name: m.from_me ? 'You' : senderName(m) || phoneText(phoneLabel(m.sender_phone || '')),
      mine: m.from_me
    });
  }
  const chips = new Map<string, ReactionChip[]>();
  for (const [id, bySender] of latest) {
    const byEmoji = new Map<string, ReactionChip>();
    for (const r of bySender.values()) {
      const chip = byEmoji.get(r.emoji) ?? { emoji: r.emoji, names: [], mine: false };
      chip.names.push(r.name);
      chip.mine ||= r.mine;
      byEmoji.set(r.emoji, chip);
    }
    if (byEmoji.size > 0) {
      chips.set(
        id,
        [...byEmoji.values()].sort((a, b) => b.names.length - a.names.length)
      );
    }
  }
  return chips;
}

function ReactionChips(props: { chips: ReactionChip[] }) {
  return (
    <ul class="flex flex-wrap gap-1 -mt-2 mx-2 relative" aria-label="Reactions">
      <For each={props.chips}>
        {(chip) => (
          <li
            title={chip.names.join(', ')}
            aria-label={`${chip.emoji} from ${chip.names.join(', ')}`}
            class={[
              'h-6 px-1.5 inline-flex items-center gap-1 rounded-full bg-surface border text-sm leading-none shadow-sm',
              chip.mine ? 'border-accent/60' : 'border-border-light'
            ]}
          >
            <span aria-hidden="true">{chip.emoji}</span>
            <Show when={chip.names.length > 1}>
              <span aria-hidden="true" class="text-[11px] tabular-nums text-text-muted">
                {chip.names.length}
              </span>
            </Show>
          </li>
        )}
      </For>
    </ul>
  );
}

function MessageRow(props: {
  m: ChatMessage;
  actions: RowActions;
  highlighted: boolean;
  /** Search words to mark in the text while the row flashes after a search jump. */
  terms: string[] | null;
  reactions: ReactionChip[] | undefined;
}) {
  const m = () => props.m;
  const hasMedia = () => m().kind in KIND_ICON;
  const name = () => senderName(m());
  const colorKey = () => m().sender_jid || m().sender_phone || '';
  let article: HTMLElement | undefined;

  const [menuOpen, setMenuOpen] = createSignal(false);
  const [menuPoint, setMenuPoint] = createSignal<{ x: number; y: number } | null>(null);
  /** When Shift+F10 or the menu key opened the menu: the browser's own menu event follows. */
  let keyOpenedAt = -Infinity;
  const onContextMenu = (e: MouseEvent) => {
    if (performance.now() - keyOpenedAt < 500) {
      e.preventDefault();
      return;
    }
    // Links, players and selected text keep the browser's menu (new tab, copy selection).
    if (e.target instanceof Element && e.target.closest('a[href], audio, video')) return;
    const selection = window.getSelection();
    if (selection && !selection.isCollapsed && article?.contains(selection.anchorNode)) return;
    e.preventDefault();
    setMenuPoint({ x: e.clientX, y: e.clientY });
    setMenuOpen(true);
  };
  const onKeyDown = (e: KeyboardEvent) => {
    if (e.key !== 'ContextMenu' && !(e.shiftKey && e.key === 'F10')) return;
    e.preventDefault();
    keyOpenedAt = performance.now();
    setMenuPoint(null);
    setMenuOpen(true);
  };

  return (
    <Switch
      fallback={
        <div
          class={['group/msg flex flex-col', m().from_me ? 'items-end' : 'items-start']}
          onKeyDown={onKeyDown}
        >
          <div class={['w-full flex items-start gap-1', { 'flex-row-reverse': m().from_me }]}>
            {/* Focusable outside the tab order: a clicked bubble takes Shift+F10. */}
            <article
              ref={article}
              tabindex="-1"
              onContextMenu={onContextMenu}
              class={[
                'max-w-[min(560px,85%)] max-sm:max-w-[92%] min-w-0 flex flex-col gap-1 px-3 pt-2 pb-[7px] rounded-xl outline-none transition-shadow duration-300',
                m().from_me ? 'bg-wa-bubble' : 'bg-card border border-border',
                {
                  'ring-2 ring-accent shadow-[0_0_0_4px_color-mix(in_oklab,var(--color-accent)_22%,transparent)]':
                    props.highlighted
                }
              ]}
            >
              <Show when={!m().from_me && props.actions.group}>
                <div class="flex items-center gap-1.5 min-w-0 text-xs leading-4">
                  <Show
                    when={name()}
                    fallback={
                      <span
                        class={['font-semibold tabular-nums text-[11px]', senderColor(colorKey())]}
                      >
                        <MaskedPhone value={phoneLabel(m().sender_phone || '')} />
                      </span>
                    }
                  >
                    <span class={['font-semibold truncate', senderColor(colorKey())]}>
                      {name()}
                    </span>
                    <Show when={m().sender_phone}>
                      {(phone) => (
                        <span class="tabular-nums text-[11px] leading-[14px] text-text-muted whitespace-nowrap">
                          <MaskedPhone value={phoneLabel(phone())} />
                        </span>
                      )}
                    </Show>
                  </Show>
                </div>
              </Show>
              {/* A message deleted for everyone keeps only its sender, time and ticks. */}
              <Show when={!m().deleted}>
                <Show when={m().quoted_id}>
                  {(id) => <QuotedBlock m={m()} onJump={() => props.actions.jumpTo(id())} />}
                </Show>
                <Show when={hasMedia()}>
                  <MediaBlock m={m()} actions={props.actions} />
                </Show>
                <Show when={m().link}>
                  {(link) => <LinkCard link={link()} m={m()} actions={props.actions} />}
                </Show>
              </Show>
              <div class="flex items-end gap-3 min-w-0">
                <Show
                  when={!m().deleted}
                  fallback={
                    <p
                      class={[
                        'flex-1 min-w-0 flex items-center gap-1.5 text-[13px] leading-[18px] italic',
                        m().from_me ? 'text-text-secondary' : 'text-text-muted'
                      ]}
                    >
                      <Ban size={13} class="shrink-0" />
                      {deletedText(m())}
                    </p>
                  }
                >
                  <p
                    class={[
                      'flex-1 min-w-0 text-[13px] leading-[18px] whitespace-pre-wrap break-words',
                      m().kind === 'other' && !m().body
                        ? 'italic text-text-muted'
                        : 'text-text-main'
                    ]}
                  >
                    <Show
                      when={m().kind === 'other'}
                      fallback={<Linkified text={m().body ?? ''} terms={props.terms} />}
                    >
                      {m().body ?? "This type of message can't be shown here."}
                      <span class="block mt-0.5 text-[11px] italic text-text-muted">
                        Open it in WhatsApp on the phone.
                      </span>
                    </Show>
                  </p>
                </Show>
                <span
                  class={[
                    'shrink-0 flex items-center gap-1 tabular-nums text-[11px] leading-[14px]',
                    m().from_me ? 'text-text-secondary' : 'text-text-muted'
                  ]}
                >
                  <Show when={m().from_me}>
                    <span class="sm:hidden">You ·</span>
                  </Show>
                  <Show when={!m().deleted && m().edited_ms}>
                    {(at) => (
                      <span title={`Edited ${new Date(at()).toLocaleString()}`}>Edited</span>
                    )}
                  </Show>
                  <time datetime={new Date(m().timestamp_ms).toISOString()}>
                    {formatTime(m().timestamp_ms)}
                  </time>
                  <Show when={m().from_me}>
                    <MessageTicks
                      m={m()}
                      state={props.actions.readState(m())}
                      chat={props.actions.chat}
                      group={props.actions.group}
                    />
                  </Show>
                </span>
              </div>
            </article>
            <MessageMenu
              m={m()}
              actions={props.actions}
              open={menuOpen()}
              point={menuPoint()}
              onOpenChange={(open) => {
                if (open) setMenuPoint(null);
                setMenuOpen(open);
              }}
            />
          </div>
          <Show when={!m().deleted && props.reactions}>
            {(chips) => <ReactionChips chips={chips()} />}
          </Show>
        </div>
      }
    >
      <Match when={m().kind === 'system'}>
        <p class="self-center max-w-[85%] text-center text-[11px] leading-4 text-text-muted italic">
          {m().body || (props.actions.group ? 'Group settings changed' : 'Chat settings changed')}
        </p>
      </Match>
    </Switch>
  );
}

/** How close to either end of the loaded window scrolling pages in more, in pixels. */
const EDGE_PX = 600;

/** A local day as `YYYY-MM-DD`, the value of a date input. */
function isoDay(ms: number): string {
  const d = new Date(ms);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`;
}

const HISTORY_BTN =
  'h-6 px-1.5 gap-1 border-none bg-transparent text-[11px] font-bold rounded-md outline-none focus-visible:ring-2 focus-visible:ring-accent/70';

/**
 * Stored history of the open chat, newest at the bottom. The pane holds a bounded window of it:
 * scrolling near the top pages back, near the bottom pages forward, and the store drops pages
 * from the far end. Past the stored history, "Sync from phone" asks the linked phone for older
 * messages.
 *
 * Rows use `content-visibility: auto` instead of a virtualizer: rows vary in height (media,
 * link cards, reactions, date dividers) and grow as previews load, which a virtualizer has to
 * measure and correct for, while the browser skips layout and paint of off-screen rows on its
 * own and keeps find-in-page, focus and `scrollIntoView` working. The window cap bounds the DOM.
 */
export default function ChatMessages(props: { session: ChatSession }) {
  const chat = () => props.session.ref;
  let root: HTMLDivElement | undefined;
  let scroller: HTMLDivElement | undefined;
  let content: HTMLDivElement | undefined;
  let rowsEl: HTMLDivElement | undefined;
  let dateInput: HTMLInputElement | undefined;
  /** Follow new rows only while the reader is at the bottom of the live end. */
  let atBottom = true;
  /** Scroll events before the first placement (bottom or a jump) are not the reader's. */
  let ready = false;
  /** Where the last pin left the scroll position; scroll events at it are the pin's own. */
  let pinnedTop = -1;
  /** Where the unread divider placement left the scroll position; its scroll events keep it. */
  let placedTop = -1;
  /** Until then a smooth jump is scrolling: edge paging waits, so it does not cut the jump off. */
  let quietUntil = 0;
  /**
   * The first row in view and its offset from the scroller's top, kept as the reader scrolls.
   * When pages land above or rows drop, the row is put back at that offset.
   */
  let anchor: { id: string; offset: number } | null = null;
  let handledTarget = 0;
  let lastNewestId = 0;
  const [awayFromBottom, setAwayFromBottom] = createSignal(false);

  const captureAnchor = () => {
    if (!scroller || !rowsEl || rowsEl.children.length === 0) {
      anchor = null;
      return;
    }
    const top = scroller.getBoundingClientRect().top;
    const items = rowsEl.children;
    // Rows are in order, so the first one reaching into view is found by bisection.
    let lo = 0;
    let hi = items.length - 1;
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      if (items[mid].getBoundingClientRect().bottom <= top) lo = mid + 1;
      else hi = mid;
    }
    const el = items[lo] as HTMLElement;
    anchor = { id: el.dataset.rowId ?? '', offset: el.getBoundingClientRect().top - top };
  };

  const restoreAnchor = () => {
    if (!scroller || !rowsEl || !anchor) return;
    const el = rowsEl.querySelector<HTMLElement>(`[data-row-id="${anchor.id}"]`);
    if (!el) return;
    const offset = el.getBoundingClientRect().top - scroller.getBoundingClientRect().top;
    if (offset !== anchor.offset) scroller.scrollTop += offset - anchor.offset;
  };

  const pinToBottom = () => {
    if (!scroller) return;
    scroller.scrollTop = scroller.scrollHeight;
    pinnedTop = scroller.scrollTop;
    atBottom = true;
    setAwayFromBottom(false);
    captureAnchor();
  };

  const following = () => atBottom && !props.session.hasMoreAfter();

  // Previews load and the pane resizes after the rows render: stay pinned while at the bottom.
  onSettled(() => {
    if (!content || !scroller) return;
    const observer = new ResizeObserver(() => {
      if (ready && following()) pinToBottom();
    });
    observer.observe(content);
    observer.observe(scroller);
    return () => observer.disconnect();
  });

  const smoothMotion = () => !window.matchMedia('(prefers-reduced-motion: reduce)').matches;
  /** The flashing row after a jump, and the search words to mark in it. */
  const [highlighted, setHighlighted] = createSignal<{ id: number; terms: string[] | null } | null>(
    null
  );
  let highlightTimer: number | undefined;
  let settleTimer: number | undefined;

  /**
   * Scrolls to where the store asked: the bottom, a jumped-to message, a day's first row, or the
   * unread divider.
   */
  const scrollToTarget = (target: MessageScrollTarget) => {
    if (!scroller || !rowsEl) return;
    ready = true;
    if (target.kind === 'bottom') {
      pinToBottom();
      return;
    }
    if (target.kind === 'unread') {
      const row = rowsEl.querySelector<HTMLElement>(`[data-row-id="${target.id}"]`);
      if (!row) {
        pinToBottom();
        return;
      }
      // The divider stays where it lands while previews below it load; the list follows new
      // messages again once the reader scrolls to the bottom.
      const place = () => {
        if (!scroller) return;
        row.scrollIntoView({ block: 'start' });
        atBottom = false;
        placedTop = scroller.scrollTop;
        captureAnchor();
      };
      place();
      // Rows above render at their real height only now; place it once more.
      requestAnimationFrame(place);
      return;
    }
    const row = rowsEl.querySelector<HTMLElement>(`[data-row-id="${target.id}"]`);
    if (!row) return;
    atBottom = false;
    const el = target.kind === 'message' ? (row.querySelector('article') ?? row) : row;
    const block = target.kind === 'message' ? 'center' : 'start';
    const distance = Math.abs(
      el.getBoundingClientRect().top - scroller.getBoundingClientRect().top
    );
    window.clearTimeout(settleTimer);
    if (smoothMotion() && distance < scroller.clientHeight * 2) {
      quietUntil = performance.now() + 700;
      el.scrollIntoView({ block, behavior: 'smooth' });
      // Rows the scroll passes render at their real height only as they come into view, which
      // moves the target; once the scroll ends, place it again if it drifted.
      settleTimer = window.setTimeout(() => {
        if (!scroller || !el.isConnected || target.seq !== handledTarget) return;
        const box = scroller.getBoundingClientRect();
        const at = el.getBoundingClientRect();
        const want = block === 'center' ? box.top + (box.height - at.height) / 2 : box.top;
        if (Math.abs(at.top - want) < 24) return;
        quietUntil = performance.now() + 500;
        el.scrollIntoView({ block, behavior: 'smooth' });
      }, 700);
    } else {
      el.scrollIntoView({ block });
      // Rows around it render at their real height only now; place it once more.
      requestAnimationFrame(() => {
        el.scrollIntoView({ block });
        captureAnchor();
      });
    }
    if (target.kind === 'message') {
      const terms = target.query ? searchTerms(target.query) : [];
      setHighlighted({ id: target.id, terms: terms.length > 0 ? terms : null });
      window.clearTimeout(highlightTimer);
      highlightTimer = window.setTimeout(() => setHighlighted(null), 1800);
    }
  };

  // The window changed (a page landed, rows dropped, new rows arrived) or a jump asked for a
  // place. Runs after the rows rendered.
  createEffect(
    () => ({
      list: props.session.messages(),
      target: props.session.scrollTarget(),
      // Set with the window in the same commit, so it adds no runs of its own.
      after: props.session.hasMoreAfter()
    }),
    ({ list, target, after }) => {
      const newest = list[list.length - 1];
      // Ids only grow: a deleted newest row uncovers an older one, which is not a new send.
      const sentByMe = !!newest && newest.id > lastNewestId && newest.from_me && lastNewestId !== 0;
      lastNewestId = newest?.id ?? 0;
      if (target && target.seq !== handledTarget) {
        handledTarget = target.seq;
        scrollToTarget(target);
        return;
      }
      if (!ready) return;
      if (!after && (atBottom || sentByMe)) pinToBottom();
      else restoreAnchor();
    }
  );

  /** Reactions show on the message they react to, not as rows of their own. */
  const visibleMessages = createMemo(() =>
    props.session.messages().filter((m) => m.kind !== 'reaction')
  );
  const reactions = createMemo(() => reactionsByMessage(props.session.messages()));

  const [viewing, setViewing] = createSignal<ChatMessage | null>(null);
  const actions: RowActions = {
    get chat() {
      return chat();
    },
    get group() {
      return chatKindOf(chat().jid) === 'group';
    },
    openMedia: setViewing,
    jumpTo: (messageId) => props.session.jumpToMessage(messageId),
    readState: (m) => props.session.readState(m),
    get accountId() {
      return chat().accountId;
    },
    get connected() {
      return accountOnline();
    },
    get admin() {
      const d = props.session.detail();
      return (
        d?.kind === 'group' &&
        (d.is_admin ?? (d.self_role === 'admin' || d.self_role === 'superadmin'))
      );
    },
    get blocked() {
      return props.session.detail()?.send_block_reason ?? null;
    },
    startEdit: (m) => props.session.startEdit(m),
    deleteMessage: (m, scope) => props.session.deleteMessage(m, scope),
    refocus: (m) => {
      const button = rowsEl?.querySelector<HTMLElement>(
        `[data-row-id="${m.id}"] button[aria-haspopup]`
      );
      (button ?? scroller)?.focus({ preventScroll: true });
    }
  };

  // The open photo or video was deleted, here or by its sender: the viewer closes.
  createEffect(
    () => {
      const open = viewing();
      if (!open) return false;
      const row = props.session.messages().find((r) => r.id === open.id);
      return !row || !!row.deleted;
    },
    (gone) => {
      if (gone) setViewing(null);
    }
  );

  /**
   * The "N unread messages" divider: above the first incoming message after the read point,
   * once the window shows where the unread messages start.
   */
  const listed = createMemo(() => chatListEntry(chat()));
  const unreadDivider = createMemo(() => {
    const c = listed();
    const count = c?.unread_count ?? 0;
    if (!c || count <= 0) return null;
    const readUpto = c.read_upto_ms ?? null;
    const rows = props.session.messages();
    if (!unreadStartKnown(rows, readUpto, props.session.hasMoreBefore())) return null;
    const first = firstUnreadMessage(rows, readUpto);
    return first ? { id: first.id, count } : null;
  });
  const readBlocked = () => !accountOnline() || chatReadBusy(chat());

  const onScroll = () => {
    if (!scroller || !ready) return;
    const { scrollTop, scrollHeight, clientHeight } = scroller;
    const fromBottom = scrollHeight - scrollTop - clientHeight;
    // A pin's scroll event can arrive after a preview grew the rows: it is not the reader leaving.
    if (scrollTop !== placedTop) {
      placedTop = -1;
      atBottom = scrollTop === pinnedTop || fromBottom < 80;
    }
    setAwayFromBottom(fromBottom > clientHeight);
    captureAnchor();
    if (performance.now() < quietUntil || props.session.jumpLoading()) return;
    if (scrollTop < EDGE_PX) {
      if (props.session.hasMoreBefore()) props.session.loadOlder();
      else if (scrollTop < 48 && !props.session.olderLoading() && autoSync()) {
        // Past the stored history: ask the phone, as long as it keeps sending pages.
        props.session.requestHistorySync();
      }
    }
    if (fromBottom < EDGE_PX && props.session.hasMoreAfter()) props.session.loadNewer();
  };

  /** Back to the newest messages: reloads them when the window is elsewhere in the history. */
  const jumpToLatest = () => {
    if (!scroller) return;
    if (props.session.hasMoreAfter()) {
      props.session.loadLatest();
      return;
    }
    atBottom = true;
    scroller.scrollTo({ top: scroller.scrollHeight, behavior: smoothMotion() ? 'smooth' : 'auto' });
  };
  const newCount = () => props.session.newSinceLeft();
  const latestLabel = () =>
    newCount() > 0 ? `Jump to latest messages, ${newCount()} new` : 'Jump to latest messages';

  /** Opens the date picker at a divider; picking a day loads the history from that day. */
  const openDatePicker = (ms: number, from: HTMLElement) => {
    if (!dateInput || !root) return;
    const box = root.getBoundingClientRect();
    const at = from.getBoundingClientRect();
    // The browser places its picker at the input, so the input sits under the divider.
    dateInput.style.left = `${at.left - box.left}px`;
    dateInput.style.top = `${at.bottom - box.top}px`;
    dateInput.max = isoDay(Date.now());
    dateInput.value = isoDay(ms);
    try {
      dateInput.showPicker();
    } catch {
      dateInput.focus();
    }
  };
  const onDatePicked = (value: string) => {
    const [y, m, d] = value.split('-').map(Number);
    if (!y || !m || !d) return;
    props.session.jumpToDate(new Date(y, m - 1, d).getTime());
  };

  /** Scrolling past the archive asks the phone again only after a page that may have more. */
  const autoSync = () => {
    const s = props.session.historySync().status;
    return accountOnline() && (s === 'idle' || s === 'delivered');
  };

  // The phone's page landed: show it above the rows, keeping the reader's place.
  createEffect(
    () => props.session.historySync(),
    (s) => {
      if (s.status === 'delivered') props.session.loadOlder();
    }
  );

  const accountOnline = () => {
    const account = accounts().find((a) => a.account_id === chat().accountId);
    return !!account && getAccountStatusState(account.status) === 'Connected';
  };
  const syncBusy = () => {
    const s = props.session.historySync().status;
    return s === 'requesting' || s === 'waiting';
  };
  const syncNote = () => {
    const s = props.session.historySync();
    if (!accountOnline() && s.status === 'idle') {
      return `${chat().accountId} is offline. Connect it to sync history from the phone.`;
    }
    switch (s.status) {
      case 'no_anchor':
        return 'This chat has no stored message to sync from yet. A full history sync on the Devices page can fill it.';
      case 'offline':
        return `${chat().accountId} is offline. Connect it to sync history from the phone.`;
      case 'timeout':
        return "The phone hasn't answered. Keep WhatsApp open on the phone and try again.";
      case 'delivered':
        return `The phone sent ${s.received} older message${s.received === 1 ? '' : 's'}.`;
      case 'empty':
        return s.reason === 'complete'
          ? 'This is the start of the chat history.'
          : s.reason === 'no_access'
            ? "Your phone didn't share older messages for this chat."
            : 'The phone sent no older messages this time. Try again later.';
      case 'error':
        return `Could not request history: ${s.message}`;
      default:
        return null;
    }
  };

  return (
    <div ref={root} class="relative flex-1 min-h-0 flex flex-col">
      {/* `isolate` lets Chrome reuse this list's paint while a hover transition elsewhere
          (composer buttons) repaints; without it every frame of that transition re-records every
          message. Focusable outside the tab order, so a click among the messages puts focus in
          the pane, where Ctrl or Cmd+F opens the chat search. */}
      <div
        ref={scroller}
        tabindex="-1"
        onScroll={onScroll}
        class="isolate flex-1 min-h-0 overflow-y-auto bg-bg px-6 py-2.5 max-[900px]:px-3 outline-none"
        aria-busy={
          props.session.messagesLoaded() && !props.session.jumpLoading() ? 'false' : 'true'
        }
      >
        <div ref={content} class="min-h-full flex flex-col">
          <Show
            when={props.session.messagesLoaded()}
            fallback={
              <p class="py-10 text-center text-xs text-text-muted" role="status">
                Loading messages…
              </p>
            }
          >
            <Show
              when={props.session.messages().length > 0}
              fallback={
                <div class="flex-1 min-h-48 flex items-center justify-center py-10">
                  <div class="max-w-xs text-center space-y-2">
                    <div class="w-10 h-10 mx-auto rounded-xl bg-surface border border-border-light flex items-center justify-center text-text-muted">
                      <MessagesSquare size={18} />
                    </div>
                    <h3 class="text-sm font-semibold text-text-main">No stored history yet</h3>
                    <p class="text-xs text-text-muted leading-relaxed">
                      Messages appear here as they arrive. To load older ones now, ask the phone for
                      a full history sync.
                    </p>
                    <button
                      type="button"
                      class="btn-secondary leading-(--text-xs--line-height) mx-auto"
                      onClick={() => switchView('devices')}
                    >
                      Sync full history on Devices
                    </button>
                  </div>
                </div>
              }
            >
              {/* History controls */}
              <div class="flex flex-col items-center gap-1.5 pb-2.5">
                <div class="flex items-center gap-1 px-2.5 py-1 rounded-full bg-card border border-border">
                  <button
                    type="button"
                    class={[
                      HISTORY_BTN,
                      'text-text-secondary hover:text-text-main disabled:opacity-50'
                    ]}
                    disabled={!props.session.hasMoreBefore() || props.session.olderLoading()}
                    title={
                      props.session.hasMoreBefore()
                        ? 'Load older stored messages'
                        : 'Every stored message is loaded; sync from the phone for older ones'
                    }
                    onClick={() => props.session.loadOlder()}
                  >
                    <Show when={props.session.olderLoading()} fallback={<ArrowUp size={11} />}>
                      <RefreshCw size={11} class="animate-spin" />
                    </Show>
                    Load older
                  </button>
                  <span aria-hidden="true" class="text-xs text-text-muted">
                    ·
                  </span>
                  <button
                    type="button"
                    class={[HISTORY_BTN, 'text-info hover:text-info-light disabled:opacity-70']}
                    disabled={syncBusy() || !accountOnline()}
                    title="Ask the linked phone for older messages of this chat"
                    onClick={() => props.session.requestHistorySync()}
                  >
                    <RefreshCw size={11} class={syncBusy() ? 'animate-spin' : ''} />
                    {props.session.historySync().status === 'waiting'
                      ? 'Requested, waiting for phone…'
                      : props.session.historySync().status === 'requesting'
                        ? 'Requesting…'
                        : 'Sync from phone'}
                  </button>
                </div>
                <p
                  role="status"
                  class={[
                    'max-w-md text-center text-[11px] leading-4',
                    props.session.historySync().status === 'error' ||
                    props.session.historySync().status === 'offline'
                      ? 'text-danger'
                      : 'text-text-muted'
                  ]}
                >
                  {syncNote()}
                </p>
              </div>

              {/* One element per message, date divider included, so the anchor and the jumps
                  address a row by its id; the padding holds the jump highlight, which the
                  row's paint containment would otherwise clip. Rows are keyed by id: an edit or
                  a delete that replaces a message keeps its row, focus included. */}
              <div ref={rowsEl} class="flex flex-col">
                <For each={visibleMessages()} keyed={(m) => m.id}>
                  {(m, i) => {
                    const newDay = () => {
                      const prev = visibleMessages()[i() - 1];
                      return (
                        !prev ||
                        new Date(prev.timestamp_ms).toDateString() !==
                          new Date(m().timestamp_ms).toDateString()
                      );
                    };
                    return (
                      <div
                        data-row-id={m().id}
                        class="flex flex-col py-1 -mx-2.5 px-2.5 scroll-my-3 [content-visibility:auto] [contain-intrinsic-size:auto_72px]"
                      >
                        <Show when={newDay()}>
                          <div class="flex justify-center pt-1 pb-2">
                            <button
                              type="button"
                              title="Jump to a date"
                              aria-label={`${dayLabel(m().timestamp_ms)}. Jump to a date`}
                              class="h-auto px-3 py-1 rounded-full bg-card border border-border text-[11px] leading-[14px] font-bold text-text-muted hover:text-text-main hover:border-border-light outline-none focus-visible:ring-2 focus-visible:ring-accent/70"
                              onClick={(e) => openDatePicker(m().timestamp_ms, e.currentTarget)}
                            >
                              {dayLabel(m().timestamp_ms)}
                            </button>
                          </div>
                        </Show>
                        <Show when={unreadDivider()?.id === m().id}>
                          <div class="flex items-center gap-2.5 pt-1 pb-2">
                            <span aria-hidden="true" class="h-px flex-1 bg-accent/35" />
                            <span class="flex items-center gap-1 pl-3 pr-1 py-0.5 rounded-full bg-card border border-accent/45 text-[11px] leading-[14px] font-bold">
                              <span class="text-accent-hover tabular-nums whitespace-nowrap">
                                {`${unreadDivider()!.count} unread message${unreadDivider()!.count === 1 ? '' : 's'}`}
                              </span>
                              <span aria-hidden="true" class="text-text-muted">
                                ·
                              </span>
                              <button
                                type="button"
                                title={
                                  accountOnline()
                                    ? 'Mark as read. Senders see blue ticks'
                                    : `${chat().accountId} is offline. Connect it to mark as read`
                                }
                                aria-disabled={readBlocked() ? 'true' : undefined}
                                class={[
                                  HISTORY_BTN,
                                  'text-text-main hover:text-accent-hover aria-disabled:opacity-50 aria-disabled:hover:text-text-main'
                                ]}
                                onClick={() => !readBlocked() && markChatRead(chat())}
                              >
                                Mark as read
                              </button>
                            </span>
                            <span aria-hidden="true" class="h-px flex-1 bg-accent/35" />
                          </div>
                        </Show>
                        <MessageRow
                          m={m()}
                          actions={actions}
                          highlighted={highlighted()?.id === m().id}
                          terms={highlighted()?.id === m().id ? highlighted()!.terms : null}
                          reactions={reactions().get(m().message_id)}
                        />
                      </div>
                    );
                  }}
                </For>
              </div>

              <Show when={props.session.hasMoreAfter()}>
                <div class="flex justify-center pt-2.5">
                  <div class="flex items-center px-2.5 py-1 rounded-full bg-card border border-border">
                    <button
                      type="button"
                      class={[
                        HISTORY_BTN,
                        'text-text-secondary hover:text-text-main disabled:opacity-50'
                      ]}
                      disabled={props.session.newerLoading()}
                      title="Load newer stored messages"
                      onClick={() => props.session.loadNewer()}
                    >
                      <Show
                        when={props.session.newerLoading()}
                        fallback={<ArrowUp size={11} class="rotate-180" />}
                      >
                        <RefreshCw size={11} class="animate-spin" />
                      </Show>
                      Load newer
                    </button>
                  </div>
                </div>
              </Show>
            </Show>
          </Show>
        </div>
      </div>

      <Show when={props.session.jumpLoading() && props.session.messagesLoaded()}>
        <p
          role="status"
          class="pointer-events-none absolute top-3 left-1/2 -translate-x-1/2 z-10 px-3 py-1 rounded-full bg-card border border-border-light text-[11px] leading-4 font-bold text-text-muted shadow-md"
        >
          Loading messages…
        </p>
      </Show>

      <Show
        when={props.session.messagesLoaded() && (props.session.hasMoreAfter() || awayFromBottom())}
      >
        {/* Elevated over the rows it floats on, so it reads as a control and not a message. */}
        <button
          type="button"
          aria-label={latestLabel()}
          title={latestLabel()}
          class="absolute right-4 bottom-3 z-10 h-9 min-w-9 px-2.5 gap-1.5 justify-center rounded-full bg-card border border-border-light text-text-main text-xs font-bold shadow-lg hover:bg-surface-hover outline-none focus-visible:ring-2 focus-visible:ring-accent/70"
          onClick={jumpToLatest}
        >
          <Show when={newCount() > 0}>
            <span class="tabular-nums text-accent-hover">
              {newCount() > 99 ? '99+' : newCount()} new
            </span>
          </Show>
          <ChevronDown size={16} />
        </button>
      </Show>

      {/* The native date picker of the dividers; `showPicker` opens it under the pressed one. */}
      <input
        ref={dateInput}
        type="date"
        tabindex="-1"
        aria-hidden="true"
        class="absolute w-px h-px p-0 border-0 opacity-0 pointer-events-none"
        onChange={(e) => onDatePicked(e.currentTarget.value)}
      />

      <ChatMediaViewer
        chat={chat()}
        message={viewing()}
        hd={(() => {
          const m = viewing();
          return !!m && !!props.session.readState(m).hd;
        })()}
        sender={(() => {
          const m = viewing();
          if (!m) return '';
          return m.from_me ? 'You' : senderName(m) || phoneText(phoneLabel(m.sender_phone || ''));
        })()}
        onClose={() => setViewing(null)}
      />
    </div>
  );
}
