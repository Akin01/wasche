import { dynamic, type JSX } from '@solidjs/web';
import {
  createEffect,
  createMemo,
  createSignal,
  createUniqueId,
  flush,
  For,
  onSettled,
  Show,
  untrack,
  type Component
} from 'solid-js';
import {
  Building2,
  ChevronDown,
  Columns2,
  MessageSquareDot,
  Hash,
  Megaphone,
  PanelLeftClose,
  Pin,
  RefreshCw,
  Search,
  Smartphone,
  User,
  Users,
  X
} from '../../icons';
import {
  accounts,
  chatFilters,
  chatUnreadOnly,
  setChatUnreadOnly,
  chatKindOf,
  chatPins,
  chatsLoaded,
  chatsRefreshing,
  chatTab,
  fetchChats,
  refreshPersonalChats,
  focusedChat,
  groupChats,
  isChatPinned,
  openChat,
  personalChats,
  sameChat,
  setChatFilters,
  switchChatTab,
  switchView,
  toggleChatPin,
  type ChatRef
} from '../store';
import { getAccountStatusState, type Chat, type ChatKind, type GroupChat } from '../types';
import { phoneText } from '../MaskedPhone';
import Segmented from '../Segmented';
import { badgeCount, groupTitle, isUnread, listTime, personalTitle, unreadLabel } from './format';
import ChatAvatar, { avatarMissing } from './ChatAvatar';
import { startChatDrag } from './chatDrag';
import MessageSearchResults from './MessageSearchResults';
import TipButton from '../TipButton';

const collapsedStorageKey = (kind: ChatKind) => `wasche_chat_tree_collapsed_${kind}`;

function readCollapsed(kind: ChatKind): ReadonlySet<string> {
  try {
    const raw = JSON.parse(localStorage.getItem(collapsedStorageKey(kind)) || '[]');
    return new Set(Array.isArray(raw) ? raw.filter((k) => typeof k === 'string') : []);
  } catch {
    return new Set();
  }
}

const accountKey = (accountId: string) => `a:${accountId}`;
const chatKey = (c: { account_id: string; jid: string }) => `c:${c.account_id}:${c.jid}`;

interface Row {
  key: string;
  level: 1 | 2 | 3;
  parentKey: string | null;
  /** Position among its siblings (1-based) and their count, for aria-posinset/setsize. */
  pos: number;
  size: number;
  expandable: boolean;
  /** Set on account rows. `phone` is masked at render, not here, so a reveal does not
   *  rebuild the rows. */
  account?: { id: string; phone: string | null; online: boolean; count: number; unread: number };
  /** Set on chat rows. */
  chat?: Chat;
}

/** Icon of a group row: communities, their announcement and general sub-groups, plain groups. */
function groupIcon(g: GroupChat): {
  icon: Component<{ size?: number; class?: JSX.ClassValue }>;
  tone: string;
} {
  if (g.is_parent) return { icon: Building2, tone: 'text-info' };
  if (g.subgroup_kind === 'announcement') return { icon: Megaphone, tone: 'text-warning' };
  if (g.subgroup_kind === 'general') return { icon: Hash, tone: 'text-text-muted' };
  return { icon: Users, tone: 'text-text-muted' };
}

/** Matches a group by subject, a person by name or by the digits of their number. */
function chatMatches(c: Chat, q: string, digits: string): boolean {
  if (!q) return true;
  if (c.kind === 'group') return (c.subject || '').toLowerCase().includes(q);
  return (
    (c.name || '').toLowerCase().includes(q) ||
    (digits.length > 0 && (c.phone_number || '').replace(/\D/g, '').includes(digits))
  );
}

/** Last row (of the first `count`) that starts at or above `y`; `starts` is ascending. */
function rowAt(starts: Float64Array, count: number, y: number): number {
  let lo = 0;
  let hi = count - 1;
  while (lo < hi) {
    const mid = (lo + hi + 1) >> 1;
    if (starts[mid] <= y) lo = mid;
    else hi = mid - 1;
  }
  return lo;
}

/** Rows kept rendered past each edge of the scroller, so a fast scroll does not show a gap. */
const OVERSCAN = 10;

const INDENT = { 1: 'pl-2', 2: 'pl-6', 3: 'pl-11' } as const;
/** Row actions shown on hover or keyboard focus; the row's own keys reach the same actions. */
const ROW_ACTION =
  'w-6 h-6 p-0 shrink-0 rounded-md justify-center border-none bg-transparent hover:bg-white/10';
const ROW_ACTION_IDLE = 'text-text-muted hover:text-text-main';
/** Buttons beside the list filter: 40 px touch targets on phones, 32 px beside the list. */
const FILTER_BTN =
  'w-10 h-10 min-[901px]:w-8 min-[901px]:h-8 p-0 shrink-0 rounded-[10px] min-[901px]:rounded-lg justify-center bg-card border border-border-light text-text-muted hover:text-text-main aria-disabled:opacity-40 aria-disabled:hover:text-text-muted outline-none focus-visible:ring-2 focus-visible:ring-accent/70';
/** WhatsApp's unread count: accent with the page's dark text, which passes AA on it. */
/**
 * A chat's unread count, or a dot when it is marked unread with none; its spoken form joins the
 * row's accessible name.
 */
function UnreadBadge(props: { chat: Chat }) {
  const count = () => props.chat.unread_count ?? 0;
  return (
    <Show when={isUnread(props.chat)}>
      <span
        aria-hidden="true"
        title={unreadLabel(props.chat)}
        class={count() > 0 ? 'count-pill' : 'w-2.5 h-2.5 mx-1 shrink-0 rounded-full bg-accent'}
      >
        {count() > 0 ? badgeCount(count()) : ''}
      </span>
      <span class="sr-only">, {unreadLabel(props.chat)}</span>
    </Show>
  );
}

/** Ctrl+click on Windows and Linux, Cmd+click on macOS: open in a new pane. */
export const wantsSplit = (e: MouseEvent | KeyboardEvent) => e.ctrlKey || e.metaKey;

/** A chat's icon when it has no photo: communities, sub-groups, groups, people. */
export function ChatIcon(props: { chat: Chat; selected: boolean }) {
  const icon = () =>
    props.chat.kind === 'group' ? groupIcon(props.chat) : { icon: User, tone: 'text-text-muted' };
  const Icon = dynamic(() => icon().icon);
  return <Icon size={13} class={['shrink-0', props.selected ? 'text-accent' : icon().tone]} />;
}

/**
 * Pinned chats that are in the lists, in pin order. A pin whose chat is not (left, removed,
 * account gone) stays saved but hidden until it returns.
 */
export function createPinnedChats() {
  return createMemo(() => {
    const out: { ref: ChatRef; chat: Chat }[] = [];
    for (const ref of chatPins()) {
      const list: Chat[] = chatKindOf(ref.jid) === 'group' ? groupChats() : personalChats();
      const chat = list.find((c) => c.account_id === ref.accountId && c.jid === ref.jid);
      if (chat) out.push({ ref, chat });
    }
    return out;
  });
}

/** Pinned chats of both kinds, above the Groups / Personal switch. */
function PinnedChats() {
  const headingId = createUniqueId();
  const pins = createPinnedChats();
  /** Kind glyphs only when both kinds are pinned; a missing photo already shows the kind. */
  const mixedKinds = () => new Set(pins().map((p) => p.chat.kind)).size > 1;
  const manyAccounts = () =>
    accounts().length > 1 || new Set(pins().map((p) => p.ref.accountId)).size > 1;
  const titleOf = (c: Chat) => (c.kind === 'group' ? groupTitle(c) : personalTitle(c));

  return (
    <Show when={pins().length > 0}>
      <section aria-labelledby={headingId} class="mb-2 pb-2 border-b border-border">
        <h2 id={headingId} class="px-2 mb-1 text-[11px] font-semibold text-text-muted">
          Pinned
        </h2>
        <ul class="max-h-44 overflow-y-auto -mx-1 px-1 py-0.5 space-y-0.5">
          <For each={pins()} keyed={(p) => chatKey(p.chat)}>
            {(pin) => {
              const selected = () => sameChat(pin().ref, focusedChat());
              const open = (split: boolean) =>
                openChat(pin().ref, { side: split ? 'right' : 'replace' });
              return (
                <li class="group relative">
                  <button
                    type="button"
                    draggable="true"
                    aria-current={selected() ? 'true' : undefined}
                    aria-keyshortcuts="Control+Enter Meta+Enter"
                    title={`${titleOf(pin().chat)}: Ctrl or Cmd+click to open in a new pane`}
                    class={[
                      'w-full flex gap-2 h-10 min-[901px]:h-8 pl-2 pr-2 group-hover:pr-8 group-focus-within:pr-8 rounded-lg border-none text-[13px] min-[901px]:text-xs text-left outline-none transition-colors focus-visible:ring-2 focus-visible:ring-accent/70',
                      selected()
                        ? 'bg-surface-hover text-text-main font-semibold'
                        : 'bg-transparent hover:bg-surface text-text-secondary font-normal'
                    ]}
                    onClick={(e) => open(wantsSplit(e))}
                    onKeyDown={(e) => {
                      if (e.key !== 'Enter' || !wantsSplit(e)) return;
                      e.preventDefault();
                      open(true);
                    }}
                    onDragStart={(e) => startChatDrag(e, pin().ref)}
                  >
                    <span class="w-5 h-5 shrink-0 flex items-center justify-center">
                      <ChatAvatar
                        chat={pin().ref}
                        size={20}
                        fallback={<ChatIcon chat={pin().chat} selected={selected()} />}
                      />
                    </span>
                    <span
                      class={[
                        'flex-1 min-w-0 truncate',
                        { 'font-semibold text-text-main': isUnread(pin().chat) }
                      ]}
                    >
                      {titleOf(pin().chat)}
                    </span>
                    <UnreadBadge chat={pin().chat} />
                    <Show when={mixedKinds() && !avatarMissing(pin().ref)}>
                      <Show
                        when={pin().chat.kind === 'group'}
                        fallback={<User size={11} class="shrink-0 text-text-muted" />}
                      >
                        <Users size={11} class="shrink-0 text-text-muted" />
                      </Show>
                    </Show>
                    <Show when={manyAccounts()}>
                      <span class="max-w-[40%] truncate font-normal text-[11px] text-text-muted group-hover:hidden group-focus-within:hidden">
                        {pin().ref.accountId}
                      </span>
                    </Show>
                  </button>
                  <button
                    type="button"
                    class={[
                      ROW_ACTION,
                      ROW_ACTION_IDLE,
                      'absolute right-1 top-1/2 -translate-y-1/2 opacity-0 group-hover:opacity-100 focus-visible:opacity-100 outline-none focus-visible:ring-2 focus-visible:ring-accent/70'
                    ]}
                    aria-label={`Unpin ${titleOf(pin().chat)}`}
                    title="Unpin"
                    onClick={() => toggleChatPin(pin().ref)}
                  >
                    <X size={12} />
                  </button>
                </li>
              );
            }}
          </For>
        </ul>
      </section>
    </Show>
  );
}

const KIND_TEXT = {
  group: {
    tree: 'Group chats by linked number',
    filter: 'Filter groups by subject',
    placeholder: 'Search groups…',
    noneOnline: 'No group chats',
    noneOffline: 'No cached group chats',
    noMatch: 'No groups match',
    noUnreadMatch: 'No unread groups match',
    loading: 'Loading group chats…',
    count: (n: number) => `${n} group chat${n === 1 ? '' : 's'}`
  },
  personal: {
    tree: 'Personal chats by linked number',
    filter: 'Filter by name or number',
    placeholder: 'Search people…',
    noneOnline: 'No personal chats stored yet',
    noneOffline: 'No personal chats stored yet',
    noMatch: 'No personal chats match',
    noUnreadMatch: 'No unread personal chats match',
    loading: 'Loading personal chats…',
    count: (n: number) => `${n} personal chat${n === 1 ? '' : 's'}`
  }
} as const;

/**
 * Linked numbers and their chats, one tab per kind: number → group (community sub-groups one
 * level deeper), or number → person, newest message first. Same WAI-ARIA tree keyboard model as
 * the device tree, flattened with aria-level. Each tab keeps its own filter and open branches.
 */
export default function ChatTree(props: {
  id?: string;
  class?: JSX.ClassValue;
  /** Shows a button that collapses the side panel holding the tree. */
  onCollapse?: () => void;
}) {
  const [collapsed, setCollapsed] = createSignal<Record<ChatKind, ReadonlySet<string>>>({
    group: readCollapsed('group'),
    personal: readCollapsed('personal')
  });
  const [focusKey, setFocusKey] = createSignal<string | null>(null);
  let treeRef: HTMLUListElement | undefined;
  let filterInput: HTMLInputElement | undefined;
  let scroller: HTMLDivElement | undefined;
  /** The two lists share one scroller, so each tab's offset is kept and restored on a switch. */
  const [scrollByKind, setScrollByKind] = createSignal<Record<ChatKind, number>>({
    group: 0,
    personal: 0
  });
  createEffect(chatTab, (kind) => {
    // The tab switch restores that tab's offset once; scrolling must not re-run this.
    if (scroller) scroller.scrollTop = untrack(() => scrollByKind()[kind]);
  });
  /** Takes the scroller's offset into the open tab's slot, at most once a frame. */
  let scrollFrame = 0;
  const onScroll = () => {
    scrollFrame ||= requestAnimationFrame(() => {
      scrollFrame = 0;
      if (scroller) {
        const top = scroller.scrollTop;
        setScrollByKind((prev) => ({ ...prev, [chatTab()]: top }));
      }
    });
  };

  // Only the rows in view are rendered. A row is `h-10` up to 900 px wide and `h-8` above, in
  // rem, so its height and the 0.125rem gap between rows are read from the page, not assumed.
  const [viewportH, setViewportH] = createSignal(window.innerHeight);
  const [rowH, setRowH] = createSignal(matchMedia('(min-width: 901px)').matches ? 32 : 40);
  const [rowGap, setRowGap] = createSignal(2);
  const measure = () => {
    if (!scroller) return;
    setViewportH(scroller.clientHeight);
    setRowGap(parseFloat(getComputedStyle(document.documentElement).fontSize) / 8);
    const h = treeRef?.querySelector('[role="treeitem"]')?.getBoundingClientRect().height;
    if (h) setRowH(h);
  };
  onSettled(() => {
    if (!scroller) return;
    const observer = new ResizeObserver(measure);
    observer.observe(scroller);
    return () => {
      observer.disconnect();
      cancelAnimationFrame(scrollFrame);
    };
  });

  const text = () => KIND_TEXT[chatTab()];
  const query = () => chatFilters()[chatTab()];
  const unreadOnly = () => chatUnreadOnly()[chatTab()];
  const toggleUnreadOnly = () => {
    const kind = chatTab();
    setChatUnreadOnly((prev) => ({ ...prev, [kind]: !prev[kind] }));
  };

  /** Chats of each kind with unread messages or marked unread, for the tab badges. */
  const unreadChats = createMemo(() => {
    let group = 0;
    let personal = 0;
    for (const c of groupChats()) if (isUnread(c)) group++;
    for (const c of personalChats()) if (isUnread(c)) personal++;
    return { group, personal };
  });
  // The name truncates before the count does when the list is narrow.
  const tabLabel = (label: string, kind: ChatKind) => (
    <span class="flex items-center min-w-0">
      <span class="truncate">{label}</span>
      <Show when={unreadChats()[kind] > 0}>
        <span aria-hidden="true" class="count-pill ml-1 min-w-4 h-4 text-[10px]">
          {badgeCount(unreadChats()[kind])}
        </span>
        <span class="sr-only">, {unreadChats()[kind]} unread</span>
      </Show>
    </span>
  );
  // Built once: a new label on every count change would remount the tabs and drop their focus.
  // The badge takes the icon's place, so both names fit a narrow list.
  const tabOptions = [
    {
      value: 'group' as const,
      label: tabLabel('Groups', 'group'),
      get icon() {
        return unreadChats().group > 0 ? undefined : Users;
      }
    },
    {
      value: 'personal' as const,
      label: tabLabel('Personal', 'personal'),
      get icon() {
        return unreadChats().personal > 0 ? undefined : User;
      }
    }
  ];
  const setQuery = (value: string) => {
    const kind = chatTab();
    setChatFilters((prev) => ({ ...prev, [kind]: value }));
  };

  const anyConnected = () =>
    accounts().some((a) => getAccountStatusState(a.status) === 'Connected');

  /** Every row before collapsing, with the filter applied (a match keeps its community). */
  const allRows = createMemo(() => {
    const q = query().trim().toLowerCase();
    const digits = q.replace(/\D/g, '');
    const only = unreadOnly();
    const open = only ? focusedChat() : null;
    // The Unread filter keeps the open chat listed after it is marked read.
    const matches = (c: Chat) =>
      chatMatches(c, q, digits) &&
      (!only || isUnread(c) || (open?.accountId === c.account_id && open.jid === c.jid));
    const byAccount = new Map<string, Chat[]>();
    for (const c of chatTab() === 'group' ? groupChats() : personalChats()) {
      const list = byAccount.get(c.account_id);
      if (list) list.push(c);
      else byAccount.set(c.account_id, [c]);
    }
    const ids = accounts().map((a) => a.account_id);
    for (const id of byAccount.keys()) if (!ids.includes(id)) ids.push(id);

    const rows: Row[] = [];
    const accountRows: Row[] = [];
    for (const id of ids) {
      const chats = byAccount.get(id) || [];
      const jids = new Set(chats.map((c) => c.jid));
      const kidsOf = new Map<string, Chat[]>();
      for (const c of chats) {
        if (c.kind !== 'group' || !c.parent_jid) continue;
        const list = kidsOf.get(c.parent_jid);
        if (list) list.push(c);
        else kidsOf.set(c.parent_jid, [c]);
      }
      const isParent = (c: Chat) => c.kind === 'group' && c.is_parent;
      const children = (parent: Chat) => kidsOf.get(parent.jid) || [];
      // Sub-groups whose community is not listed show at the top level.
      const top = chats.filter(
        (c) => c.kind !== 'group' || !c.parent_jid || !jids.has(c.parent_jid)
      );
      const visibleTop = top.filter(
        (c) => matches(c) || (isParent(c) && children(c).some(matches))
      );
      if ((q || only) && visibleTop.length === 0) continue;

      const account = accounts().find((a) => a.account_id === id);
      const online = !!account && getAccountStatusState(account.status) === 'Connected';
      const aKey = accountKey(id);
      const accountRow: Row = {
        key: aKey,
        level: 1,
        parentKey: null,
        pos: 0,
        size: 0,
        expandable: true,
        account: {
          id,
          phone: online && account?.phone_number ? `+${account.phone_number}` : null,
          online,
          count: chats.length,
          unread: chats.reduce((n, c) => (isUnread(c) ? n + 1 : n), 0)
        }
      };
      accountRows.push(accountRow);
      rows.push(accountRow);
      visibleTop.forEach((c, i) => {
        // A community matching the search lists all its sub-groups; unread ones only list theirs.
        const kids = isParent(c)
          ? children(c).filter((k) => matches(k) || (!only && matches(c)))
          : [];
        rows.push({
          key: chatKey(c),
          level: 2,
          parentKey: aKey,
          pos: i + 1,
          size: visibleTop.length,
          expandable: kids.length > 0,
          chat: c
        });
        kids.forEach((k, j) =>
          rows.push({
            key: chatKey(k),
            level: 3,
            parentKey: chatKey(c),
            pos: j + 1,
            size: kids.length,
            expandable: false,
            chat: k
          })
        );
      });
    }
    accountRows.forEach((r, i) => {
      r.pos = i + 1;
      r.size = accountRows.length;
    });
    return rows;
  });

  /** While filtering every branch is open, so matches are never hidden. */
  const isOpen = (key: string) =>
    !!query().trim() || unreadOnly() || !collapsed()[chatTab()].has(key);

  const visibleRows = createMemo(() => {
    const rows = allRows();
    const out: Row[] = [];
    const closed = new Set<string>();
    for (const r of rows) {
      if (r.parentKey && closed.has(r.parentKey)) {
        if (r.expandable) closed.add(r.key);
        continue;
      }
      out.push(r);
      if (r.expandable && !isOpen(r.key)) closed.add(r.key);
    }
    return out;
  });

  /** Accounts without chats get a placeholder line (not a tree item) one row tall. */
  const emptyAccount = (r: Row) =>
    r.account && r.account.count === 0 && !query().trim() && !unreadOnly() && isOpen(r.key);

  const indexByKey = createMemo(() => new Map(visibleRows().map((r, i) => [r.key, i])));

  /** Top of each visible row in the tree, plus the end of the last one. */
  const layout = createMemo(() => {
    const rows = visibleRows();
    const h = rowH();
    const gap = rowGap();
    const starts = new Float64Array(rows.length + 1);
    for (let i = 0; i < rows.length; i++) {
      starts[i + 1] = starts[i] + (emptyAccount(rows[i]) ? 2 * h : h) + gap;
    }
    return { starts, height: rows.length ? starts[rows.length] - gap : 0 };
  });

  /** Rows in view, with overscan. The tree is the scroller's first child, so offsets match. */
  const range = createMemo(
    () => {
      const count = visibleRows().length;
      if (!count) return { start: 0, end: 0 };
      const { starts, height } = layout();
      const vh = viewportH();
      const top = Math.max(0, Math.min(scrollByKind()[chatTab()], height - vh));
      return {
        start: Math.max(0, rowAt(starts, count, top) - OVERSCAN),
        end: Math.min(count, rowAt(starts, count, top + vh) + 1 + OVERSCAN)
      };
    },
    { equals: (a, b) => a.start === b.start && a.end === b.end }
  );

  const selectedKey = () => {
    const sel = focusedChat();
    return sel ? chatKey({ account_id: sel.accountId, jid: sel.jid }) : null;
  };

  /** The one item reachable with Tab: the last focused item, else the selection, else the first. */
  const tabStop = createMemo(() => {
    const index = indexByKey();
    const key = focusKey();
    if (key && index.has(key)) return key;
    const sel = selectedKey();
    return sel && index.has(sel) ? sel : visibleRows()[0]?.key;
  });

  /** The rows in view, plus the Tab stop wherever it is, so Tab and the focused row stay put. */
  const renderedRows = createMemo(() => {
    const rows = visibleRows();
    const { start, end } = range();
    const out = rows.slice(start, end);
    const stopKey = tabStop();
    const stop = stopKey ? indexByKey().get(stopKey) : undefined;
    if (stop !== undefined && stop < start) out.unshift(rows[stop]);
    else if (stop !== undefined && stop >= end) out.push(rows[stop]);
    return out;
  });

  /** Measures once rows first show: the guessed row height may not match the page's rem. */
  createEffect(
    () => visibleRows().length > 0,
    (shown) => {
      if (shown) measure();
    }
  );

  /** Scrolls the least distance that shows row `i` whole. */
  const revealRow = (i: number) => {
    if (!scroller) return;
    const top = layout().starts[i];
    const bottom = top + rowH();
    const view = scroller.scrollTop;
    const next =
      top < view
        ? Math.floor(top)
        : bottom > view + scroller.clientHeight
          ? Math.ceil(bottom - scroller.clientHeight)
          : view;
    if (next === view) return;
    scroller.scrollTop = next;
    const applied = scroller.scrollTop;
    setScrollByKind((prev) => ({ ...prev, [chatTab()]: applied }));
  };

  /**
   * A chat opened from elsewhere (a pin, a search hit, a link) scrolls into view when the tree
   * shows its tab. A tab switch keeps that tab's own offset instead.
   */
  createEffect(
    () => {
      const key = selectedKey();
      const index = key ? indexByKey().get(key) : undefined;
      return { tab: chatTab(), key: index === undefined ? null : key, index };
    },
    (now, before) => {
      if (!now.key || (before && (before.tab !== now.tab || before.key === now.key))) return;
      // Scrolls by the layout as it is now; a later layout change is not a new selection.
      if (now.index !== undefined) untrack(() => revealRow(now.index!));
    }
  );

  const toggle = (key: string, open?: boolean) => {
    const kind = chatTab();
    const next = new Set(collapsed()[kind]);
    if (open ?? next.has(key)) next.delete(key);
    else next.add(key);
    setCollapsed((prev) => ({ ...prev, [kind]: next }));
    try {
      localStorage.setItem(collapsedStorageKey(kind), JSON.stringify([...next]));
    } catch {}
  };

  /** Focuses a row, rendering and scrolling to it first when it is out of view. */
  const focusItem = (key: string) => {
    const i = indexByKey().get(key);
    if (i === undefined) return;
    setFocusKey(key);
    revealRow(i);
    flush();
    treeRef
      ?.querySelector<HTMLElement>(`[data-key="${CSS.escape(key)}"]`)
      ?.focus({ preventScroll: true });
  };

  /** Opens a chat row (in a new pane with `split`) or toggles a branch. */
  const activate = (r: Row, split = false) => {
    setFocusKey(r.key);
    if (r.chat) {
      openChat(
        { accountId: r.chat.account_id, jid: r.chat.jid },
        { side: split ? 'right' : 'replace' }
      );
    } else toggle(r.key);
  };

  const handleKeyDown = (e: KeyboardEvent, r: Row) => {
    const rows = visibleRows();
    const idx = indexByKey().get(r.key) ?? 0;
    // PageUp/PageDown move by the rows that fit in the scroller, less one kept for context.
    const page = Math.max(1, Math.floor(viewportH() / (rowH() + rowGap())) - 1);
    switch (e.key) {
      case 'ArrowDown':
        if (idx < rows.length - 1) focusItem(rows[idx + 1].key);
        break;
      case 'ArrowUp':
        if (idx > 0) focusItem(rows[idx - 1].key);
        break;
      case 'PageDown':
        focusItem(rows[Math.min(rows.length - 1, idx + page)].key);
        break;
      case 'PageUp':
        focusItem(rows[Math.max(0, idx - page)].key);
        break;
      case 'Home':
        focusItem(rows[0].key);
        break;
      case 'End':
        focusItem(rows[rows.length - 1].key);
        break;
      case 'ArrowRight':
        if (!r.expandable) return;
        if (!isOpen(r.key)) toggle(r.key, true);
        else if (rows[idx + 1]?.parentKey === r.key) focusItem(rows[idx + 1].key);
        break;
      case 'ArrowLeft':
        if (r.expandable && isOpen(r.key)) toggle(r.key, false);
        else if (r.parentKey) focusItem(r.parentKey);
        break;
      case 'Enter':
      case ' ':
        activate(r, wantsSplit(e));
        break;
      default:
        return;
    }
    e.preventDefault();
  };

  /**
   * Groups: each number lists its groups from WhatsApp again. Personal chats come from stored
   * messages, so their refresh updates the names saved in the phone's contacts instead.
   */
  const refreshTitle = () =>
    !anyConnected()
      ? 'No linked number is connected'
      : chatTab() === 'group'
        ? 'Refresh group chats from WhatsApp'
        : 'Update names from your phone contacts';
  const refresh = () => {
    if (!anyConnected() || chatsRefreshing()) return;
    if (chatTab() === 'group') fetchChats(true);
    else refreshPersonalChats();
  };

  return (
    <section
      id={props.id}
      aria-label="Chats by linked number"
      class={[
        'card p-2.5 flex flex-col min-h-0 max-[900px]:bg-transparent max-[900px]:border-none max-[900px]:p-0',
        props.class ?? ''
      ]}
    >
      <PinnedChats />
      <div class="flex items-center gap-1.5 mb-2">
        <Segmented
          mode="tabs"
          size="md"
          fill
          label="Chat type"
          class="flex-1 min-w-0"
          options={tabOptions}
          value={chatTab()}
          onChange={switchChatTab}
        />
        <Show when={props.onCollapse}>
          {(collapse) => (
            <TipButton
              class="icon-btn w-7 h-7 rounded-md disabled:opacity-40 disabled:hover:bg-transparent max-[900px]:hidden"
              data-panel-collapse
              aria-label="Collapse chat list"
              tip="Collapse chat list"
              onClick={() => collapse()()}
            >
              <PanelLeftClose size={14} />
            </TipButton>
          )}
        </Show>
      </div>

      <div role="tabpanel" aria-label={text().tree} class="flex-1 min-h-0 flex flex-col">
        <div class="flex items-center gap-2 mb-2">
          <div class="search-input-wrap flex-1 min-w-0">
            <Search size={14} class="search-icon" />
            <input
              ref={filterInput}
              type="search"
              placeholder={text().placeholder}
              aria-label={text().filter}
              class="search-input w-full max-[900px]:h-10 max-[900px]:rounded-[10px]"
              value={query()}
              onInput={(e) => setQuery(e.currentTarget.value)}
            />
          </div>
          <TipButton
            class={[
              FILTER_BTN,
              'aria-pressed:text-accent-hover aria-pressed:border-accent/60 aria-pressed:bg-accent-dim'
            ]}
            aria-label="Unread only"
            aria-pressed={unreadOnly() ? 'true' : 'false'}
            tip={unreadOnly() ? 'Show all chats' : 'Show only unread chats'}
            onClick={toggleUnreadOnly}
          >
            <MessageSquareDot size={14} />
          </TipButton>
          <TipButton
            class={FILTER_BTN}
            aria-label={refreshTitle()}
            aria-disabled={!anyConnected() || chatsRefreshing() ? 'true' : undefined}
            tip={refreshTitle()}
            onClick={refresh}
          >
            <RefreshCw size={14} class={chatsRefreshing() ? 'animate-spin' : ''} />
          </TipButton>
        </div>

        {/* `isolate`: keeps hover transitions elsewhere from re-recording every row's paint. */}
        <div
          ref={scroller}
          class="isolate flex-1 min-h-0 overflow-y-auto -mx-1 px-1"
          onScroll={onScroll}
        >
          <Show
            when={chatsLoaded() || accounts().length > 0}
            fallback={<p class="px-2 py-3 text-xs text-text-muted">{text().loading}</p>}
          >
            <Show
              when={visibleRows().length > 0}
              fallback={
                <Show
                  when={query().trim() || unreadOnly()}
                  fallback={
                    <div class="px-2 py-6 text-center space-y-3">
                      <p class="text-xs text-text-muted leading-relaxed">
                        No linked numbers yet. Link a WhatsApp number to see its chats.
                      </p>
                      <button
                        type="button"
                        class="btn-secondary leading-(--text-xs--line-height)"
                        onClick={() => switchView('devices')}
                      >
                        Go to Devices
                      </button>
                    </div>
                  }
                >
                  <p class="px-2 py-3 text-xs text-text-muted">
                    <Show
                      when={query().trim()}
                      fallback={
                        <span class="flex flex-col items-start gap-2">
                          No unread chats.
                          <button
                            type="button"
                            class="btn-secondary leading-(--text-xs--line-height)"
                            onClick={toggleUnreadOnly}
                          >
                            Show all chats
                          </button>
                        </span>
                      }
                    >
                      {unreadOnly() ? text().noUnreadMatch : text().noMatch} “{query().trim()}”.
                    </Show>
                  </p>
                </Show>
              }
            >
              <ul
                ref={treeRef}
                role="tree"
                aria-label={text().tree}
                class="relative"
                style={{ height: `${layout().height}px` }}
              >
                {/* Keyed by row key: the rows are rebuilt whenever the polled lists change, and
                    an identity-keyed list would remount every row and reload its avatar. */}
                <For each={renderedRows()} keyed={(r) => r.key}>
                  {(row) => {
                    const selected = () => row().key === selectedKey();
                    const left = () => {
                      const c = row().chat;
                      return c?.kind === 'group' && !!c.left_at;
                    };
                    const offline = () => !!row().account && !row().account!.online;
                    const top = () => layout().starts[indexByKey().get(row().key) ?? 0];
                    return (
                      <li role="none" class="absolute inset-x-0" style={{ top: `${top()}px` }}>
                        <div
                          data-key={row().key}
                          draggable={row().chat ? 'true' : undefined}
                          aria-keyshortcuts={row().chat ? 'Control+Enter Meta+Enter' : undefined}
                          onDragStart={(e) => {
                            const c = row().chat;
                            if (c) startChatDrag(e, { accountId: c.account_id, jid: c.jid });
                          }}
                          role="treeitem"
                          aria-level={row().level}
                          aria-posinset={row().pos}
                          aria-setsize={row().size}
                          aria-expanded={
                            row().expandable ? (isOpen(row().key) ? 'true' : 'false') : undefined
                          }
                          aria-selected={row().chat ? (selected() ? 'true' : 'false') : undefined}
                          tabindex={tabStop() === row().key ? 0 : -1}
                          title={
                            left()
                              ? `${groupTitle(row().chat as GroupChat)}: this number left the group (cached)`
                              : undefined
                          }
                          class={[
                            'group',
                            'tree-row h-10 min-[901px]:h-8 pr-2 text-[13px] min-[901px]:text-xs',
                            INDENT[row().level],
                            selected()
                              ? 'bg-surface-hover font-semibold'
                              : ['hover:bg-surface', { 'font-semibold': !!row().account }],
                            left() || offline()
                              ? 'text-text-muted'
                              : selected() || row().account
                                ? 'text-text-main'
                                : 'text-text-secondary',
                            { 'opacity-55': left(), 'opacity-60': offline() }
                          ]}
                          onClick={(e) => activate(row(), wantsSplit(e))}
                          onKeyDown={(e) => handleKeyDown(e, row())}
                          onFocusIn={() => setFocusKey(row().key)}
                        >
                          <Show when={row().expandable}>
                            <button
                              type="button"
                              tabindex={-1}
                              aria-hidden="true"
                              class="w-4 h-4 shrink-0 justify-center text-text-muted hover:text-text-main border-none bg-transparent p-0"
                              onClick={(e) => {
                                e.stopPropagation();
                                toggle(row().key);
                              }}
                            >
                              <ChevronDown
                                size={13}
                                class={[
                                  'transition-transform duration-150',
                                  { '-rotate-90': !isOpen(row().key) }
                                ]}
                              />
                            </button>
                          </Show>
                          <Show when={row().account}>
                            {(a) => (
                              <>
                                <span
                                  aria-hidden="true"
                                  class={[
                                    'w-[7px] h-[7px] rounded-full shrink-0',
                                    a().online ? 'bg-accent' : 'bg-danger'
                                  ]}
                                />
                                <Smartphone size={13} class="shrink-0 text-text-muted" />
                                <span class="flex-1 min-w-0 truncate">
                                  {!a().online
                                    ? `${a().id} (offline)`
                                    : a().phone
                                      ? `${a().id} (${phoneText(a().phone!)})`
                                      : a().id}
                                </span>
                                <Show when={a().unread > 0}>
                                  <span class="font-semibold tabular-nums text-[11px] text-accent-hover whitespace-nowrap">
                                    {a().unread} unread
                                    <span class="sr-only"> chats,</span>
                                  </span>
                                </Show>
                                <span
                                  class="font-normal tabular-nums text-[11px] text-text-muted"
                                  title={text().count(a().count)}
                                >
                                  {a().count}
                                </span>
                              </>
                            )}
                          </Show>
                          <Show when={row().chat}>
                            {(c) => {
                              const ref = () => ({ accountId: c().account_id, jid: c().jid });
                              const pinned = () => isChatPinned(ref());
                              const title = () => {
                                const x = c();
                                return x.kind === 'group' ? groupTitle(x) : personalTitle(x);
                              };
                              const group = () => {
                                const x = c();
                                return x.kind === 'group' ? x : undefined;
                              };
                              const unread = () => (c().unread_count ?? 0) > 0;
                              return (
                                <>
                                  <span class="w-5 h-5 shrink-0 flex items-center justify-center">
                                    <ChatAvatar
                                      chat={ref()}
                                      size={20}
                                      fallback={<ChatIcon chat={c()} selected={selected()} />}
                                    />
                                  </span>
                                  <span
                                    class={[
                                      'flex-1 min-w-0 truncate',
                                      { 'font-semibold text-text-main': isUnread(c()) }
                                    ]}
                                  >
                                    {title()}
                                  </span>
                                  <Show
                                    when={
                                      group()?.participant_count != null && !unread() && group()
                                    }
                                  >
                                    {(g) => (
                                      <span
                                        class="font-normal tabular-nums text-[11px] text-text-muted group-hover:hidden group-focus-visible:hidden"
                                        title={`${g().participant_count} members`}
                                      >
                                        {g().participant_count}
                                      </span>
                                    )}
                                  </Show>
                                  <Show when={c().kind !== 'group' && c().last_message_at}>
                                    {(t) => (
                                      <time
                                        datetime={new Date(t()).toISOString()}
                                        class={[
                                          'font-normal tabular-nums text-[11px] whitespace-nowrap group-hover:hidden group-focus-visible:hidden',
                                          unread() ? 'text-accent-hover' : 'text-text-muted'
                                        ]}
                                      >
                                        {listTime(t())}
                                      </time>
                                    )}
                                  </Show>
                                  <UnreadBadge chat={c()} />
                                  {/* Mouse shortcuts; Ctrl+Enter splits and the header pins. */}
                                  <span class="hidden group-hover:flex group-focus-visible:flex items-center gap-0.5 -mr-1 shrink-0">
                                    <button
                                      type="button"
                                      tabindex={-1}
                                      aria-hidden="true"
                                      class={[ROW_ACTION, ROW_ACTION_IDLE]}
                                      title="Open in a new pane (Ctrl or Cmd+click)"
                                      onClick={(e) => {
                                        e.stopPropagation();
                                        activate(row(), true);
                                      }}
                                    >
                                      <Columns2 size={13} />
                                    </button>
                                    <button
                                      type="button"
                                      tabindex={-1}
                                      aria-hidden="true"
                                      class={[
                                        ROW_ACTION,
                                        pinned() ? 'text-accent' : ROW_ACTION_IDLE
                                      ]}
                                      title={pinned() ? 'Unpin' : 'Pin to the top of the list'}
                                      onClick={(e) => {
                                        e.stopPropagation();
                                        toggleChatPin(ref());
                                      }}
                                    >
                                      <Pin size={13} fill={pinned() ? 'currentColor' : 'none'} />
                                    </button>
                                  </span>
                                </>
                              );
                            }}
                          </Show>
                        </div>
                        <Show when={emptyAccount(row())}>
                          <p
                            aria-hidden="true"
                            class="h-10 min-[901px]:h-8 flex items-center pl-6 text-[11px] text-text-muted"
                          >
                            {row().account?.online ? text().noneOnline : text().noneOffline}
                          </p>
                        </Show>
                      </li>
                    );
                  }}
                </For>
              </ul>
            </Show>
          </Show>
          {/* Stored messages matching the filter, after the chat rows in reading and Tab order. */}
          <Show when={query().trim().length >= 2}>
            <MessageSearchResults
              query={query().trim()}
              kind={chatTab()}
              onEscape={() => {
                setQuery('');
                filterInput?.focus();
              }}
            />
          </Show>
        </div>
      </div>
    </section>
  );
}
