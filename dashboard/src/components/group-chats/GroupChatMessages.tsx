import { createEffect, createMemo, For, Match, onSettled, Show, Switch } from 'solid-js';
import {
  ArrowUp,
  CheckCheck,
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
  groupChatHasMore,
  groupChatMessages,
  groupChatMessagesLoaded,
  groupChatOlderLoading,
  historySync,
  loadOlderGroupChatMessages,
  requestGroupChatHistorySync,
  type GroupChatRef
} from '../store';
import { getAccountStatusState, type ChatMessage } from '../types';
import { MaskedPhone, phoneText } from '../MaskedPhone';
import { dayLabel, formatTime, KIND_LABEL, phoneLabel, senderColor } from './format';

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

function QuotedBlock(props: { m: ChatMessage }) {
  const who = () =>
    props.m.quoted_sender_name ||
    (props.m.quoted_sender ? phoneText(phoneLabel(props.m.quoted_sender)) : 'Message');
  return (
    <div class="flex gap-2 pl-2 pr-2.5 py-[5px] rounded-md bg-[#202c33] w-full min-w-0">
      <span
        aria-hidden="true"
        class="w-[3px] self-stretch min-h-7 rounded-[2px] bg-accent shrink-0"
      />
      <div class="min-w-0 flex flex-col gap-px">
        <span
          class={`text-[11px] leading-[14px] font-bold truncate ${senderColor(props.m.quoted_sender || '')}`}
        >
          {who()}
        </span>
        <span class="text-xs leading-4 text-text-muted line-clamp-2 break-words">
          {props.m.quoted_body || 'Quoted message'}
        </span>
      </div>
    </div>
  );
}

function MediaBlock(props: { m: ChatMessage }) {
  const label = () => KIND_LABEL[props.m.kind];
  const Icon = KIND_ICON[props.m.kind as keyof typeof KIND_ICON] ?? FileText;
  return (
    <>
      <span class="self-start max-w-full inline-flex items-center gap-[5px] px-2 py-0.5 rounded-md bg-info-dim text-info text-[11px] leading-[14px] font-bold">
        <Icon size={11} class="shrink-0" />
        <span class="truncate">
          {label()}
          <Show when={props.m.kind === 'document' && props.m.file_name}>
            {' · '}
            {props.m.file_name}
          </Show>
        </span>
      </span>
      <Show when={props.m.thumbnail}>
        {(src) => (
          <div class="relative self-start max-w-full">
            <img
              src={src()}
              alt={`${label() ?? 'Media'} preview`}
              loading="lazy"
              class={
                props.m.kind === 'sticker'
                  ? 'w-28 h-28 object-contain'
                  : 'w-[260px] max-w-full max-h-64 object-cover rounded-lg border border-border-light'
              }
            />
            <Show when={props.m.kind === 'video'}>
              <span class="absolute inset-0 flex items-center justify-center">
                <span class="w-9 h-9 rounded-full bg-black/55 flex items-center justify-center">
                  <Play size={14} fill="currentColor" class="text-white ml-0.5" />
                </span>
              </span>
            </Show>
          </div>
        )}
      </Show>
    </>
  );
}

function MessageRow(props: { m: ChatMessage }) {
  const m = () => props.m;
  const hasMedia = () => m().kind in KIND_ICON;
  const name = () => senderName(m());
  const colorKey = () => m().sender_jid || m().sender_phone || '';
  const body = () => (m().kind === 'other' ? 'Unsupported message type' : m().body);

  return (
    <Switch
      fallback={
        <div class={`flex ${m().from_me ? 'justify-end' : 'justify-start'}`}>
          <article
            class={`max-w-[min(560px,85%)] max-sm:max-w-[92%] min-w-0 flex flex-col gap-1 px-3 pt-2 pb-[7px] rounded-xl ${
              m().from_me ? 'bg-wa-bubble' : 'bg-card border border-border'
            }`}
          >
            <Show when={!m().from_me}>
              <div class="flex items-center gap-1.5 min-w-0 text-xs leading-4">
                <Show
                  when={name()}
                  fallback={
                    <span class={`font-semibold font-mono text-[11px] ${senderColor(colorKey())}`}>
                      <MaskedPhone value={phoneLabel(m().sender_phone || '')} />
                    </span>
                  }
                >
                  <span class={`font-semibold truncate ${senderColor(colorKey())}`}>{name()}</span>
                  <Show when={m().sender_phone}>
                    {(phone) => (
                      <span class="font-mono text-[11px] leading-[14px] text-text-muted whitespace-nowrap">
                        <MaskedPhone value={phoneLabel(phone())} />
                      </span>
                    )}
                  </Show>
                </Show>
              </div>
            </Show>
            <Show when={m().quoted_id}>
              <QuotedBlock m={m()} />
            </Show>
            <Show when={hasMedia()}>
              <MediaBlock m={m()} />
            </Show>
            <div class="flex items-end gap-3 min-w-0">
              <p
                class={`flex-1 min-w-0 text-[13px] leading-[18px] whitespace-pre-wrap break-words ${
                  m().kind === 'other' ? 'italic text-text-muted' : 'text-text-main'
                }`}
              >
                {body()}
              </p>
              <span
                class={`shrink-0 flex items-center gap-1 font-mono text-[11px] leading-[14px] ${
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
        </div>
      }
    >
      <Match when={m().kind === 'system'}>
        <p class="self-center max-w-[85%] text-center text-[11px] leading-4 text-text-muted italic">
          {m().body || 'Group settings changed'}
        </p>
      </Match>
      <Match when={m().kind === 'reaction'}>
        <p
          class={`text-[11px] leading-4 text-text-muted ${m().from_me ? 'text-right' : 'text-left'}`}
        >
          {m().from_me ? 'You' : name() || phoneText(phoneLabel(m().sender_phone || ''))} reacted{' '}
          <span class="text-sm not-italic">{m().body}</span> · {formatTime(m().timestamp_ms)}
        </p>
      </Match>
    </Switch>
  );
}

/**
 * Stored history of the open group, newest at the bottom. Scrolling to the top pages back through
 * the local archive; once it runs out, "Sync from phone" asks the linked phone for older messages.
 */
export default function GroupChatMessages(props: { chat: GroupChatRef }) {
  let scroller: HTMLDivElement | undefined;
  /** Follow new rows only while the reader is at the bottom. */
  let atBottom = true;
  let content: HTMLDivElement | undefined;
  let lastChat = '';
  /** The group whose rows were pinned to the bottom; scroll events from before that are stale. */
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
    await loadOlderGroupChatMessages();
    // Keep the rows on screen where they were once the older page lands above them.
    requestAnimationFrame(() => {
      if (scroller) scroller.scrollTop = scroller.scrollHeight - prevHeight + prevTop;
    });
  };

  const onScroll = () => {
    if (!scroller || pinnedChat !== `${props.chat.accountId}\n${props.chat.jid}`) return;
    // A pin's scroll event can arrive after a preview grew the rows: it is not the reader leaving.
    atBottom =
      scroller.scrollTop === pinnedTop ||
      scroller.scrollHeight - scroller.scrollTop - scroller.clientHeight < 80;
    if (scroller.scrollTop >= 48 || groupChatOlderLoading()) return;
    if (groupChatHasMore()) {
      loadOlder();
    } else if (autoSync()) {
      // Past the stored history: ask the phone, as long as it keeps sending pages.
      requestGroupChatHistorySync();
    }
  };

  /** Scrolling past the archive asks the phone again only after a page that may have more. */
  const autoSync = () => {
    const s = historySync().status;
    return accountOnline() && (s === 'idle' || s === 'delivered');
  };

  // The phone's page landed: show it above the rows, keeping the reader's place.
  createEffect(
    () => historySync(),
    (s) => {
      if (s.status === 'delivered') loadOlder();
    }
  );

  /** Changes when another group opens or a newer message arrives, not when older pages load. */
  const newest = createMemo(
    () => {
      const list = groupChatMessages();
      const last = list[list.length - 1];
      return last
        ? { chat: `${props.chat.accountId}\n${props.chat.jid}`, id: last.id, mine: last.from_me }
        : null;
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
    const account = accounts().find((a) => a.account_id === props.chat.accountId);
    return !!account && getAccountStatusState(account.status) === 'Connected';
  };
  const syncBusy = () => {
    const s = historySync().status;
    return s === 'requesting' || s === 'waiting';
  };
  const syncNote = () => {
    const s = historySync();
    if (!accountOnline() && s.status === 'idle') {
      return `${props.chat.accountId} is offline. Connect it to sync history from the phone.`;
    }
    switch (s.status) {
      case 'no_anchor':
        return 'History can be synced once the first new message of this group is stored.';
      case 'offline':
        return `${props.chat.accountId} is offline. Connect it to sync history from the phone.`;
      case 'timeout':
        return "The phone hasn't answered. Keep WhatsApp open on the phone and try again.";
      case 'delivered':
        return `The phone sent ${s.received} older message${s.received === 1 ? '' : 's'}.`;
      case 'empty':
        return s.reason === 'complete'
          ? 'This is the start of the group history.'
          : s.reason === 'no_access'
            ? 'Your phone keeps the older messages of this group to itself.'
            : 'The phone sent no older messages this time. Try again later.';
      case 'error':
        return `Could not request history: ${s.message}`;
      default:
        return null;
    }
  };

  return (
    <div
      ref={scroller}
      onScroll={onScroll}
      class="flex-1 min-h-0 overflow-y-auto bg-bg px-6 py-2.5 max-[900px]:px-3"
      aria-busy={groupChatMessagesLoaded() ? 'false' : 'true'}
    >
      <div ref={content} class="min-h-full flex flex-col">
        <Show
          when={groupChatMessagesLoaded()}
          fallback={
            <p class="py-10 text-center text-xs text-text-muted" role="status">
              Loading messages…
            </p>
          }
        >
          <Show
            when={groupChatMessages().length > 0}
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
                    class="h-6 px-1.5! gap-1! border-none! bg-transparent! text-[11px]! font-bold! text-[#d1d7db]! hover:text-text-main! disabled:opacity-50 disabled:cursor-default cursor-pointer rounded-md! outline-none focus-visible:ring-2 focus-visible:ring-accent/70"
                    disabled={!groupChatHasMore() || groupChatOlderLoading()}
                    title={
                      groupChatHasMore()
                        ? 'Load older stored messages'
                        : 'Every stored message is loaded; sync from the phone for older ones'
                    }
                    onClick={loadOlder}
                  >
                    <Show when={groupChatOlderLoading()} fallback={<ArrowUp size={11} />}>
                      <RefreshCw size={11} class="animate-spin" />
                    </Show>
                    Load older
                  </button>
                  <span aria-hidden="true" class="text-xs text-text-muted">
                    ·
                  </span>
                  <button
                    type="button"
                    class="h-6 px-1.5! gap-1! border-none! bg-transparent! text-[11px]! font-bold! text-info! hover:text-[#7fd0f2]! disabled:opacity-70 disabled:cursor-default cursor-pointer rounded-md! outline-none focus-visible:ring-2 focus-visible:ring-accent/70"
                    disabled={syncBusy() || !accountOnline()}
                    title="Ask the linked phone for older messages of this group"
                    onClick={requestGroupChatHistorySync}
                  >
                    <RefreshCw size={11} class={syncBusy() ? 'animate-spin' : ''} />
                    {historySync().status === 'waiting'
                      ? 'Requested, waiting for phone…'
                      : historySync().status === 'requesting'
                        ? 'Requesting…'
                        : 'Sync from phone'}
                  </button>
                </div>
                <p
                  role="status"
                  class={`max-w-md text-center text-[11px] leading-4 ${
                    historySync().status === 'error' || historySync().status === 'offline'
                      ? 'text-danger'
                      : 'text-text-muted'
                  }`}
                >
                  {syncNote()}
                </p>
              </div>

              <For each={groupChatMessages()}>
                {(m, i) => {
                  const newDay = () => {
                    const prev = groupChatMessages()[i() - 1];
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
                      <MessageRow m={m} />
                    </>
                  );
                }}
              </For>
            </div>
          </Show>
        </Show>
      </div>
    </div>
  );
}
