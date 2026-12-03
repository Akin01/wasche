import { createEffect, createMemo, createSignal, For, Show, type Component } from 'solid-js';
import {
  Building2,
  ChevronDown,
  Hash,
  Megaphone,
  PanelLeftClose,
  RefreshCw,
  Search,
  Smartphone,
  User,
  Users
} from '../../icons';
import {
  accounts,
  chatFilters,
  chatsLoaded,
  chatsRefreshing,
  chatTab,
  fetchChats,
  groupChats,
  personalChats,
  sameChat,
  selectChat,
  selectedChat,
  setChatFilters,
  switchChatTab,
  switchView
} from '../store';
import { getAccountStatusState, type Chat, type ChatKind, type GroupChat } from '../types';
import { phoneText } from '../MaskedPhone';
import Segmented from '../Segmented';
import { groupTitle, listTime, personalTitle } from './format';
import ChatAvatar from './ChatAvatar';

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
  account?: { id: string; phone: string | null; online: boolean; count: number };
  /** Set on chat rows. */
  chat?: Chat;
}

/** Icon of a group row: communities, their announcement and general sub-groups, plain groups. */
function groupIcon(g: GroupChat): {
  icon: Component<{ size?: number; class?: string }>;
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

const ROW_CLASS =
  'w-full flex items-center gap-2 h-10 min-[901px]:h-8 pr-2 rounded-lg text-[13px] min-[901px]:text-xs text-left cursor-pointer outline-none transition-colors focus-visible:ring-2 focus-visible:ring-accent/70';
const INDENT = { 1: 'pl-2', 2: 'pl-6', 3: 'pl-11' } as const;
const ICON_BTN =
  'w-7 h-7 p-0! rounded-md! flex items-center justify-center border-none! bg-transparent! text-text-muted! hover:text-text-main! hover:bg-[#2a3942]! disabled:opacity-40 disabled:cursor-not-allowed disabled:hover:bg-transparent! cursor-pointer outline-none focus-visible:ring-2 focus-visible:ring-accent/70';

const KIND_TEXT = {
  group: {
    tree: 'Group chats by linked number',
    filter: 'Filter groups by subject',
    noneOnline: 'No group chats',
    noneOffline: 'No cached group chats',
    noMatch: 'No groups match',
    loading: 'Loading group chats…',
    count: (n: number) => `${n} group chat${n === 1 ? '' : 's'}`
  },
  personal: {
    tree: 'Personal chats by linked number',
    filter: 'Filter by name or number',
    noneOnline: 'No personal chats stored yet',
    noneOffline: 'No personal chats stored yet',
    noMatch: 'No personal chats match',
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
  class?: string;
  /** Shows a button that collapses the side panel holding the tree. */
  onCollapse?: () => void;
}) {
  const [collapsed, setCollapsed] = createSignal<Record<ChatKind, ReadonlySet<string>>>({
    group: readCollapsed('group'),
    personal: readCollapsed('personal')
  });
  const [focusKey, setFocusKey] = createSignal<string | null>(null);
  let treeRef: HTMLUListElement | undefined;
  let scroller: HTMLDivElement | undefined;
  /** The two lists share one scroller, so each tab's offset is kept and restored on a switch. */
  const scrollByKind: Record<ChatKind, number> = { group: 0, personal: 0 };
  createEffect(chatTab, (kind) => {
    if (scroller) scroller.scrollTop = scrollByKind[kind];
  });

  const text = () => KIND_TEXT[chatTab()];
  const query = () => chatFilters()[chatTab()];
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
    const matches = (c: Chat) => chatMatches(c, q, digits);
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
      const isParent = (c: Chat) => c.kind === 'group' && c.is_parent;
      const children = (parent: Chat) =>
        chats.filter((c) => c.kind === 'group' && c.parent_jid === parent.jid);
      // Sub-groups whose community is not listed show at the top level.
      const top = chats.filter(
        (c) => c.kind !== 'group' || !c.parent_jid || !jids.has(c.parent_jid)
      );
      const visibleTop = top.filter(
        (c) => matches(c) || (isParent(c) && children(c).some(matches))
      );
      if (q && visibleTop.length === 0) continue;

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
          count: chats.length
        }
      };
      accountRows.push(accountRow);
      rows.push(accountRow);
      visibleTop.forEach((c, i) => {
        const kids = isParent(c) ? children(c).filter((k) => matches(c) || matches(k)) : [];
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
  const isOpen = (key: string) => !!query().trim() || !collapsed()[chatTab()].has(key);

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

  /** Accounts without chats get a placeholder line (not a tree item). */
  const emptyAccount = (r: Row) =>
    r.account && r.account.count === 0 && !query().trim() && isOpen(r.key);

  const selectedKey = () => {
    const sel = selectedChat();
    return sel ? chatKey({ account_id: sel.accountId, jid: sel.jid }) : null;
  };

  /** The one item reachable with Tab: the last focused item, else the selection, else the first. */
  const tabStop = () => {
    const keys = visibleRows().map((r) => r.key);
    const key = focusKey();
    if (key && keys.includes(key)) return key;
    const sel = selectedKey();
    return sel && keys.includes(sel) ? sel : keys[0];
  };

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

  const focusItem = (key: string) => {
    setFocusKey(key);
    treeRef?.querySelector<HTMLElement>(`[data-key="${CSS.escape(key)}"]`)?.focus();
  };

  const activate = (r: Row) => {
    setFocusKey(r.key);
    if (r.chat) {
      const ref = { accountId: r.chat.account_id, jid: r.chat.jid };
      if (!sameChat(ref, selectedChat())) selectChat(ref);
    } else toggle(r.key);
  };

  const handleKeyDown = (e: KeyboardEvent, r: Row) => {
    const rows = visibleRows();
    const idx = rows.findIndex((x) => x.key === r.key);
    switch (e.key) {
      case 'ArrowDown':
        if (idx < rows.length - 1) focusItem(rows[idx + 1].key);
        break;
      case 'ArrowUp':
        if (idx > 0) focusItem(rows[idx - 1].key);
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
        activate(r);
        break;
      default:
        return;
    }
    e.preventDefault();
  };

  const refreshTitle = () =>
    anyConnected() ? 'Refresh group chats from WhatsApp' : 'No linked number is connected';

  return (
    <section
      id={props.id}
      aria-label="Chats by linked number"
      class={`card p-2.5 flex flex-col min-h-0 max-[900px]:bg-transparent! max-[900px]:border-none! max-[900px]:p-0 ${props.class ?? ''}`}
    >
      <div class="flex items-center gap-1.5 mb-2">
        <Segmented
          mode="tabs"
          size="md"
          fill
          label="Chat type"
          class="flex-1 min-w-0"
          options={[
            { value: 'group' as const, label: 'Groups' },
            { value: 'personal' as const, label: 'Personal' }
          ]}
          value={chatTab()}
          onChange={switchChatTab}
        />
        <Show when={props.onCollapse}>
          {(collapse) => (
            <button
              type="button"
              class={`${ICON_BTN} max-[900px]:hidden!`}
              data-panel-collapse
              aria-label="Collapse chat list"
              title="Collapse chat list"
              onClick={() => collapse()()}
            >
              <PanelLeftClose size={14} />
            </button>
          )}
        </Show>
      </div>

      <div role="tabpanel" aria-label={text().tree} class="flex-1 min-h-0 flex flex-col">
        <div class="flex items-center gap-2 mb-2">
          <div class="search-input-wrap flex-1 min-w-0">
            <Search size={14} class="search-icon" />
            <input
              type="search"
              placeholder={`${text().filter}…`}
              aria-label={text().filter}
              class="search-input w-full! max-[900px]:h-10! max-[900px]:rounded-[10px]!"
              value={query()}
              onInput={(e) => setQuery(e.currentTarget.value)}
            />
          </div>
          <Show when={chatTab() === 'group'}>
            <button
              type="button"
              class="w-10 h-10 min-[901px]:w-8 min-[901px]:h-8 p-0! shrink-0 rounded-[10px]! min-[901px]:rounded-lg! flex items-center justify-center bg-card! border! border-border-light! text-text-muted! hover:text-text-main! disabled:opacity-40 disabled:cursor-not-allowed cursor-pointer outline-none focus-visible:ring-2 focus-visible:ring-accent/70"
              aria-label={refreshTitle()}
              title={refreshTitle()}
              disabled={!anyConnected() || chatsRefreshing()}
              onClick={() => fetchChats(true)}
            >
              <RefreshCw size={14} class={chatsRefreshing() ? 'animate-spin' : ''} />
            </button>
          </Show>
        </div>

        {/* `isolate`: keeps hover transitions elsewhere from re-recording every row's paint. */}
        <div
          ref={scroller}
          class="isolate flex-1 min-h-0 overflow-y-auto -mx-1 px-1"
          onScroll={(e) => (scrollByKind[chatTab()] = e.currentTarget.scrollTop)}
        >
          <Show
            when={chatsLoaded() || accounts().length > 0}
            fallback={<p class="px-2 py-3 text-xs text-text-muted">{text().loading}</p>}
          >
            <Show
              when={visibleRows().length > 0}
              fallback={
                <Show
                  when={query().trim()}
                  fallback={
                    <div class="px-2 py-6 text-center space-y-3">
                      <p class="text-xs text-text-muted leading-relaxed">
                        No linked numbers yet. Link a WhatsApp number to see its chats.
                      </p>
                      <button
                        type="button"
                        class="btn-secondary h-8 px-3 text-xs font-medium rounded-lg cursor-pointer"
                        onClick={() => switchView('devices')}
                      >
                        Go to Devices
                      </button>
                    </div>
                  }
                >
                  <p class="px-2 py-3 text-xs text-text-muted">
                    {text().noMatch} “{query().trim()}”.
                  </p>
                </Show>
              }
            >
              <ul ref={treeRef} role="tree" aria-label={text().tree} class="space-y-0.5">
                {/* Keyed by row key: the rows are rebuilt whenever the polled lists change, and
                    an identity-keyed list would remount every row and reload its avatar. */}
                <For each={visibleRows()} keyed={(r) => r.key}>
                  {(row) => {
                    const selected = () => row().key === selectedKey();
                    const left = () => {
                      const c = row().chat;
                      return c?.kind === 'group' && !!c.left_at;
                    };
                    const offline = () => !!row().account && !row().account!.online;
                    return (
                      <li role="none">
                        <div
                          data-key={row().key}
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
                          class={`${ROW_CLASS} ${INDENT[row().level]} ${
                            selected()
                              ? 'bg-[#2a3942] text-text-main font-semibold'
                              : `hover:bg-[#202c33] ${row().account ? 'font-semibold text-text-main' : 'text-[#d1d7db]'}`
                          } ${left() ? 'opacity-55 text-text-muted!' : ''} ${offline() ? 'opacity-60 text-text-muted!' : ''}`}
                          onClick={() => activate(row())}
                          onKeyDown={(e) => handleKeyDown(e, row())}
                        >
                          <Show when={row().expandable}>
                            <button
                              type="button"
                              tabindex={-1}
                              aria-hidden="true"
                              class="w-4 h-4 shrink-0 flex items-center justify-center text-text-muted! hover:text-text-main! cursor-pointer border-none! bg-transparent! p-0!"
                              onClick={(e) => {
                                e.stopPropagation();
                                toggle(row().key);
                              }}
                            >
                              <ChevronDown
                                size={13}
                                class={`transition-transform duration-150 ${isOpen(row().key) ? '' : '-rotate-90'}`}
                              />
                            </button>
                          </Show>
                          <Show when={row().account}>
                            {(a) => (
                              <>
                                <span
                                  aria-hidden="true"
                                  class={`w-[7px] h-[7px] rounded-full shrink-0 ${a().online ? 'bg-accent' : 'bg-danger'}`}
                                />
                                <Smartphone size={13} class="shrink-0 text-text-muted" />
                                <span class="flex-1 min-w-0 truncate">
                                  {!a().online
                                    ? `${a().id} (offline)`
                                    : a().phone
                                      ? `${a().id} (${phoneText(a().phone!)})`
                                      : a().id}
                                </span>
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
                              return (
                                <>
                                  <span class="w-5 h-5 shrink-0 flex items-center justify-center">
                                    <ChatAvatar
                                      chat={ref()}
                                      size={20}
                                      fallback={(() => {
                                        const chat = c();
                                        const { icon: Icon, tone } =
                                          chat.kind === 'group'
                                            ? groupIcon(chat)
                                            : { icon: User, tone: 'text-text-muted' };
                                        return (
                                          <Icon
                                            size={13}
                                            class={`shrink-0 ${selected() ? 'text-accent' : tone}`}
                                          />
                                        );
                                      })()}
                                    />
                                  </span>
                                  {(() => {
                                    const chat = c();
                                    return chat.kind === 'group' ? (
                                      <>
                                        <span class="flex-1 min-w-0 truncate">
                                          {groupTitle(chat)}
                                        </span>
                                        <Show when={chat.participant_count !== null}>
                                          <span
                                            class="font-normal tabular-nums text-[11px] text-text-muted"
                                            title={`${chat.participant_count} members`}
                                          >
                                            {chat.participant_count}
                                          </span>
                                        </Show>
                                      </>
                                    ) : (
                                      <>
                                        <span class="flex-1 min-w-0 truncate">
                                          {personalTitle(chat)}
                                        </span>
                                        <Show when={chat.last_message_at}>
                                          {(t) => (
                                            <time
                                              datetime={new Date(t()).toISOString()}
                                              class="font-normal tabular-nums text-[11px] text-text-muted whitespace-nowrap"
                                            >
                                              {listTime(t())}
                                            </time>
                                          )}
                                        </Show>
                                      </>
                                    );
                                  })()}
                                </>
                              );
                            }}
                          </Show>
                        </div>
                        <Show when={emptyAccount(row())}>
                          <p aria-hidden="true" class="pl-6 py-1.5 text-[11px] text-text-muted">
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
        </div>
      </div>
    </section>
  );
}
