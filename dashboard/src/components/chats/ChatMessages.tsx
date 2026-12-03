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
import type { JSX } from '@solidjs/web';
import {
  ArrowUp,
  CheckCheck,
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
  chatKey,
  chatKindOf,
  chatMediaUrl,
  showToast,
  type ChatRef,
  type ChatSession
} from '../store';
import { getAccountStatusState, type ChatMessage, type LinkPreview } from '../types';
import { MaskedPhone, phoneText } from '../MaskedPhone';
import { dayLabel, formatTime, KIND_LABEL, phoneLabel, senderColor } from './format';
import ChatMediaViewer from './ChatMediaViewer';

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
interface RowActions {
  chat: ChatRef;
  /** Group chats name the sender on incoming bubbles; a personal chat has one other person. */
  group: boolean;
  openMedia: (m: ChatMessage) => void;
  jumpTo: (messageId: string) => void;
}

const URL_PATTERN = /(https?:\/\/[^\s<>"]+[^\s<>".,:;'!?)\]}])/g;

/** Text with its web addresses as links that open in a new tab. */
function Linkified(props: { text: string }): JSX.Element {
  return (
    <For each={props.text.split(URL_PATTERN)}>
      {(part, i) =>
        i() % 2 === 1 ? (
          <a
            href={part}
            target="_blank"
            rel="noopener noreferrer"
            class="text-info underline decoration-info/40 underline-offset-2 hover:decoration-info break-all"
          >
            {part}
          </a>
        ) : (
          part
        )
      }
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
      class="flex gap-2 pl-2! pr-2.5! py-[5px]! rounded-md! bg-[#202c33]! hover:bg-[#2a3942]! border-none! w-full min-w-0 text-left cursor-pointer outline-none focus-visible:ring-2 focus-visible:ring-accent/70 transition-colors"
      onClick={props.onJump}
    >
      <span
        aria-hidden="true"
        class="w-[3px] self-stretch min-h-7 rounded-[2px] bg-accent shrink-0"
      />
      <span class="min-w-0 flex flex-col gap-px">
        <span
          class={`text-[11px] leading-[14px] font-bold truncate ${senderColor(props.m.quoted_sender || '')}`}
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
 * failed tile, so a preview that finishes loading never moves the messages around it.
 */
function VisualPreview(props: { m: ChatMessage; actions: RowActions }) {
  const m = () => props.m;
  const src = () => chatMediaUrl(props.actions.chat, m().message_id, 'preview');
  const [state, setState] = createSignal<'loading' | 'loaded' | 'failed'>('loading');
  const sticker = () => m().kind === 'sticker';
  const label = () => (m().kind === 'video' ? 'Play video' : 'Open photo');
  const box = () =>
    sticker()
      ? 'w-28 h-28'
      : 'w-[260px] max-w-full aspect-[4/3] rounded-lg border border-border-light overflow-hidden bg-[#202c33]';
  const visual = () => (
    <span class={`relative block ${box()}`}>
      <Show when={state() !== 'loaded'}>
        <span
          class={`absolute inset-0 flex items-center justify-center text-text-muted ${
            state() === 'loading' ? 'animate-pulse' : ''
          }`}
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
          class={`absolute inset-0 w-full h-full transition-opacity duration-150 ${
            sticker() ? 'object-contain' : 'object-cover'
          } ${state() === 'loaded' ? 'opacity-100' : 'opacity-0'}`}
          onLoad={() => setState('loaded')}
          onError={() => setState('failed')}
        />
      </Show>
    </span>
  );
  return (
    <Show when={!sticker()} fallback={<div class="self-start">{visual()}</div>}>
      <button
        type="button"
        aria-label={label()}
        title={label()}
        class="relative self-start max-w-full p-0! border-none! bg-transparent! rounded-lg! cursor-zoom-in outline-none focus-visible:ring-2 focus-visible:ring-accent/70 hover:brightness-110 transition-[filter]"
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
  const Icon = KIND_ICON[props.m.kind as keyof typeof KIND_ICON] ?? FileText;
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
          class={`${chipClass} hover:brightness-125 focus-ring`}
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
      class="flex gap-2.5 w-full min-w-0 p-1.5 rounded-md bg-[#202c33] hover:bg-[#2a3942] transition-colors no-underline focus-ring"
    >
      <Show when={thumb() && failedThumb() !== thumb() ? thumb() : null}>
        {(src) => (
          <img
            src={src()}
            alt=""
            loading="lazy"
            class="w-16 h-16 shrink-0 rounded object-cover bg-[#111b21]"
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
 * only their latest reaction, and an empty one takes it back, as on WhatsApp. The loaded rows
 * run back from the newest, so every reaction to a loaded message is loaded too.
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
            class={`h-6 px-1.5 inline-flex items-center gap-1 rounded-full bg-[#202c33] border text-sm leading-none shadow-sm ${
              chip.mine ? 'border-accent/60' : 'border-border-light'
            }`}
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
  reactions: ReactionChip[] | undefined;
}) {
  const m = () => props.m;
  const hasMedia = () => m().kind in KIND_ICON;
  const name = () => senderName(m());
  const colorKey = () => m().sender_jid || m().sender_phone || '';

  return (
    <Switch
      fallback={
        <div class={`flex flex-col ${m().from_me ? 'items-end' : 'items-start'}`}>
          <article
            class={`max-w-[min(560px,85%)] max-sm:max-w-[92%] min-w-0 flex flex-col gap-1 px-3 pt-2 pb-[7px] rounded-xl transition-shadow duration-300 ${
              m().from_me ? 'bg-wa-bubble' : 'bg-card border border-border'
            } ${props.highlighted ? 'ring-2 ring-accent shadow-[0_0_0_6px_rgba(0,168,132,0.18)]' : ''}`}
          >
            <Show when={!m().from_me && props.actions.group}>
              <div class="flex items-center gap-1.5 min-w-0 text-xs leading-4">
                <Show
                  when={name()}
                  fallback={
                    <span
                      class={`font-semibold tabular-nums text-[11px] ${senderColor(colorKey())}`}
                    >
                      <MaskedPhone value={phoneLabel(m().sender_phone || '')} />
                    </span>
                  }
                >
                  <span class={`font-semibold truncate ${senderColor(colorKey())}`}>{name()}</span>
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
            <Show when={m().quoted_id}>
              {(id) => <QuotedBlock m={m()} onJump={() => props.actions.jumpTo(id())} />}
            </Show>
            <Show when={hasMedia()}>
              <MediaBlock m={m()} actions={props.actions} />
            </Show>
            <Show when={m().link}>
              {(link) => <LinkCard link={link()} m={m()} actions={props.actions} />}
            </Show>
            <div class="flex items-end gap-3 min-w-0">
              <p
                class={`flex-1 min-w-0 text-[13px] leading-[18px] whitespace-pre-wrap break-words ${
                  m().kind === 'other' && !m().body ? 'italic text-text-muted' : 'text-text-main'
                }`}
              >
                <Show when={m().kind === 'other'} fallback={<Linkified text={m().body ?? ''} />}>
                  {m().body ?? "This type of message can't be shown here."}
                  <span class="block mt-0.5 text-[11px] italic text-text-muted">
                    Open it in WhatsApp on the phone.
                  </span>
                </Show>
              </p>
              <span
                class={`shrink-0 flex items-center gap-1 tabular-nums text-[11px] leading-[14px] ${
                  m().from_me ? 'text-[#d1d7db]' : 'text-text-muted'
                }`}
              >
                <Show when={m().from_me}>
                  <span class="sm:hidden">You ·</span>
                </Show>
                <time datetime={new Date(m().timestamp_ms).toISOString()}>
                  {formatTime(m().timestamp_ms)}
                </time>
                <Show when={m().from_me}>
                  <CheckCheck size={13} class="text-info" aria-hidden="true" />
                </Show>
              </span>
            </div>
          </article>
          <Show when={props.reactions}>{(chips) => <ReactionChips chips={chips()} />}</Show>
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

/**
 * Stored history of the open chat, newest at the bottom. Scrolling to the top pages back through
 * the local archive; once it runs out, "Sync from phone" asks the linked phone for older messages.
 */
export default function ChatMessages(props: { session: ChatSession }) {
  const chat = () => props.session.ref;
  let scroller: HTMLDivElement | undefined;
  /** Follow new rows only while the reader is at the bottom. */
  let atBottom = true;
  let content: HTMLDivElement | undefined;
  let lastChat = '';
  /** The chat whose rows were pinned to the bottom; scroll events from before that are stale. */
  let pinnedChat = '';

  /** Where the last pin left the scroll position; scroll events at it are the pin's own. */
  let pinnedTop = -1;
  const pinToBottom = () => {
    if (!scroller) return;
    scroller.scrollTop = scroller.scrollHeight;
    pinnedTop = scroller.scrollTop;
    atBottom = true;
  };

  // Previews load and the pane resizes after the rows render: stay pinned while at the bottom.
  onSettled(() => {
    if (!content || !scroller) return;
    const observer = new ResizeObserver(() => {
      if (atBottom) pinToBottom();
    });
    observer.observe(content);
    observer.observe(scroller);
    return () => observer.disconnect();
  });

  const loadOlder = async () => {
    if (!scroller) return;
    const prevHeight = scroller.scrollHeight;
    const prevTop = scroller.scrollTop;
    await props.session.loadOlder();
    // Keep the rows on screen where they were once the older page lands above them.
    requestAnimationFrame(() => {
      if (scroller) scroller.scrollTop = scroller.scrollHeight - prevHeight + prevTop;
    });
  };

  const nextFrame = () => {
    const { promise, resolve } = Promise.withResolvers<void>();
    requestAnimationFrame(() => resolve());
    return promise;
  };
  const [highlighted, setHighlighted] = createSignal<string | null>(null);
  let highlightTimer: number | undefined;
  let jumping = false;
  /**
   * Scrolls to a replied-to message and flashes it, paging back through the stored history
   * until it is loaded.
   */
  const jumpTo = async (messageId: string) => {
    if (jumping || !scroller) return;
    jumping = true;
    const find = () =>
      scroller?.querySelector<HTMLElement>(`[data-message-id="${CSS.escape(messageId)}"]`);
    try {
      let row = find();
      // At most 40 pages (2000 messages) back, so a reply to an unstored message stops.
      for (let page = 0; !row && props.session.hasMore() && page < 40; page++) {
        await loadOlder();
        await nextFrame();
        await nextFrame();
        row = find();
      }
      if (!row) {
        showToast("The original message isn't stored here yet.", 'info');
        return;
      }
      atBottom = false;
      const smooth = !window.matchMedia('(prefers-reduced-motion: reduce)').matches;
      row.scrollIntoView({ block: 'center', behavior: smooth ? 'smooth' : 'auto' });
      setHighlighted(messageId);
      window.clearTimeout(highlightTimer);
      highlightTimer = window.setTimeout(() => setHighlighted(null), 1800);
    } finally {
      jumping = false;
    }
  };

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
    jumpTo
  };

  const onScroll = () => {
    if (!scroller || pinnedChat !== chatKey(chat())) return;
    // A pin's scroll event can arrive after a preview grew the rows: it is not the reader leaving.
    atBottom =
      scroller.scrollTop === pinnedTop ||
      scroller.scrollHeight - scroller.scrollTop - scroller.clientHeight < 80;
    if (scroller.scrollTop >= 48 || props.session.olderLoading()) return;
    if (props.session.hasMore()) {
      loadOlder();
    } else if (autoSync()) {
      // Past the stored history: ask the phone, as long as it keeps sending pages.
      props.session.requestHistorySync();
    }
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
      if (s.status === 'delivered') loadOlder();
    }
  );

  /** Changes when another chat opens or a newer message arrives, not when older pages load. */
  const newest = createMemo(
    () => {
      const list = props.session.messages();
      const last = list[list.length - 1];
      return last ? { chat: chatKey(chat()), id: last.id, mine: last.from_me } : null;
    },
    { equals: (a, b) => a?.chat === b?.chat && a?.id === b?.id }
  );

  createEffect(newest, (last) => {
    if (!last) return;
    const opened = last.chat !== lastChat;
    lastChat = last.chat;
    if (opened || atBottom || last.mine) {
      requestAnimationFrame(() => {
        pinToBottom();
        pinnedChat = last.chat;
      });
    }
  });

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
        return 'History can be synced once the first new message of this chat is stored.';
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
    // `isolate` lets Chrome reuse this list's paint while a hover transition elsewhere (composer
    // buttons) repaints; without it every frame of that transition re-records every message.
    <div
      ref={scroller}
      onScroll={onScroll}
      class="isolate flex-1 min-h-0 overflow-y-auto bg-bg px-6 py-2.5 max-[900px]:px-3"
      aria-busy={props.session.messagesLoaded() ? 'false' : 'true'}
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
                  <div class="w-10 h-10 mx-auto rounded-xl bg-[#202c33] border border-border-light flex items-center justify-center text-text-muted">
                    <MessagesSquare size={18} />
                  </div>
                  <h3 class="text-sm font-semibold text-text-main">No stored history yet</h3>
                  <p class="text-xs text-text-muted leading-relaxed">
                    Messages appear here as they arrive. Older messages can be synced from the phone
                    once the first new one is stored.
                  </p>
                </div>
              </div>
            }
          >
            <div class="flex flex-col gap-2">
              {/* History controls */}
              <div class="flex flex-col items-center gap-1.5 pb-0.5">
                <div class="flex items-center gap-1 px-2.5 py-1 rounded-full bg-card border border-border">
                  <button
                    type="button"
                    class="h-6 px-1.5! gap-1! border-none! bg-transparent! text-[11px]! font-bold! text-[#d1d7db]! hover:text-text-main! disabled:opacity-50 disabled:cursor-not-allowed cursor-pointer rounded-md! outline-none focus-visible:ring-2 focus-visible:ring-accent/70"
                    disabled={!props.session.hasMore() || props.session.olderLoading()}
                    title={
                      props.session.hasMore()
                        ? 'Load older stored messages'
                        : 'Every stored message is loaded; sync from the phone for older ones'
                    }
                    onClick={loadOlder}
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
                    class="h-6 px-1.5! gap-1! border-none! bg-transparent! text-[11px]! font-bold! text-info! hover:text-[#7fd0f2]! disabled:opacity-70 disabled:cursor-not-allowed cursor-pointer rounded-md! outline-none focus-visible:ring-2 focus-visible:ring-accent/70"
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
                  class={`max-w-md text-center text-[11px] leading-4 ${
                    props.session.historySync().status === 'error' ||
                    props.session.historySync().status === 'offline'
                      ? 'text-danger'
                      : 'text-text-muted'
                  }`}
                >
                  {syncNote()}
                </p>
              </div>

              <For each={visibleMessages()}>
                {(m, i) => {
                  const newDay = () => {
                    const prev = visibleMessages()[i() - 1];
                    return (
                      !prev ||
                      new Date(prev.timestamp_ms).toDateString() !==
                        new Date(m.timestamp_ms).toDateString()
                    );
                  };
                  return (
                    <>
                      <Show when={newDay()}>
                        <div class="flex justify-center">
                          <span class="px-3 py-1 rounded-full bg-card border border-border text-[11px] leading-[14px] font-bold text-text-muted">
                            {dayLabel(m.timestamp_ms)}
                          </span>
                        </div>
                      </Show>
                      <div data-message-id={m.message_id} class="flex flex-col scroll-my-16">
                        <MessageRow
                          m={m}
                          actions={actions}
                          highlighted={highlighted() === m.message_id}
                          reactions={reactions().get(m.message_id)}
                        />
                      </div>
                    </>
                  );
                }}
              </For>
            </div>
          </Show>
        </Show>
      </div>
      <ChatMediaViewer
        chat={chat()}
        message={viewing()}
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
