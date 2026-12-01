import { createMemo, createSignal, For, Show, type Component } from 'solid-js';
import {
  Building2,
  ChevronDown,
  ChevronsDownUp,
  Hash,
  Megaphone,
  PanelLeftClose,
  RefreshCw,
  Search,
  Smartphone,
  Users
} from '../../icons';
import {
  accounts,
  fetchGroupChats,
  groupChats,
  groupChatsLoaded,
  groupChatsRefreshing,
  sameGroupChat,
  selectGroupChat,
  selectedGroupChat,
  switchView
} from '../store';
import { getAccountStatusState, type GroupChat } from '../types';
import { phoneText } from '../MaskedPhone';
import { groupTitle } from './format';
import GroupChatAvatar from './GroupChatAvatar';

const COLLAPSED_STORAGE_KEY = 'wasche_group_chat_tree_collapsed';

function readCollapsed(): ReadonlySet<string> {
  try {
    const raw = JSON.parse(localStorage.getItem(COLLAPSED_STORAGE_KEY) || '[]');
    return new Set(Array.isArray(raw) ? raw.filter((k) => typeof k === 'string') : []);
  } catch {
    return new Set();
  }
}

const accountKey = (accountId: string) => `a:${accountId}`;
const groupKey = (g: GroupChat) => `g:${g.account_id}:${g.jid}`;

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
  /** Set on group rows. */
  group?: GroupChat;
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

const ROW_CLASS =
  'w-full flex items-center gap-2 h-10 min-[901px]:h-8 pr-2 rounded-lg text-[13px] min-[901px]:text-xs text-left cursor-pointer outline-none transition-colors focus-visible:ring-2 focus-visible:ring-accent/70';
const INDENT = { 1: 'pl-2', 2: 'pl-6', 3: 'pl-11' } as const;
const ICON_BTN =
  'w-7 h-7 p-0! rounded-md! flex items-center justify-center border-none! bg-transparent! text-text-muted! hover:text-text-main! hover:bg-[#2a3942]! disabled:opacity-40 disabled:cursor-default disabled:hover:bg-transparent! cursor-pointer outline-none focus-visible:ring-2 focus-visible:ring-accent/70';

/**
 * Linked numbers and their WhatsApp group chats: number → group, with community sub-groups one
 * level deeper. Same WAI-ARIA tree keyboard model as the device tree, flattened with aria-level.
 */
export default function GroupChatTree(props: {
  id?: string;
  class?: string;
  /** Shows a button that collapses the side panel holding the tree. */
  onCollapse?: () => void;
}) {
  const [query, setQuery] = createSignal('');
  const [collapsed, setCollapsed] = createSignal(readCollapsed());
  const [focusKey, setFocusKey] = createSignal<string | null>(null);
  let treeRef: HTMLUListElement | undefined;

  const anyConnected = () =>
    accounts().some((a) => getAccountStatusState(a.status) === 'Connected');

  const setCollapsedPersisted = (next: ReadonlySet<string>) => {
    setCollapsed(next);
    try {
      localStorage.setItem(COLLAPSED_STORAGE_KEY, JSON.stringify([...next]));
    } catch {}
  };

  /** Every row before collapsing, with the filter applied (a match keeps its community). */
  const allRows = createMemo(() => {
    const q = query().trim().toLowerCase();
    const matches = (g: GroupChat) => !q || (g.subject || '').toLowerCase().includes(q);
    const byAccount = new Map<string, GroupChat[]>();
    for (const g of groupChats()) {
      const list = byAccount.get(g.account_id);
      if (list) list.push(g);
      else byAccount.set(g.account_id, [g]);
    }
    const ids = accounts().map((a) => a.account_id);
    for (const id of byAccount.keys()) if (!ids.includes(id)) ids.push(id);

    const rows: Row[] = [];
    const accountRows: Row[] = [];
    for (const id of ids) {
      const groups = byAccount.get(id) || [];
      const jids = new Set(groups.map((g) => g.jid));
      // Sub-groups whose community is not listed show at the top level.
      const top = groups.filter((g) => !g.parent_jid || !jids.has(g.parent_jid));
      const children = (parent: GroupChat) => groups.filter((g) => g.parent_jid === parent.jid);
      const visibleTop = top.filter(
        (g) => matches(g) || (g.is_parent && children(g).some(matches))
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
          count: groups.length
        }
      };
      accountRows.push(accountRow);
      rows.push(accountRow);
      visibleTop.forEach((g, i) => {
        const kids = g.is_parent ? children(g).filter((c) => matches(g) || matches(c)) : [];
        rows.push({
          key: groupKey(g),
          level: 2,
          parentKey: aKey,
          pos: i + 1,
          size: visibleTop.length,
          expandable: kids.length > 0,
          group: g
        });
        kids.forEach((c, j) =>
          rows.push({
            key: groupKey(c),
            level: 3,
            parentKey: groupKey(g),
            pos: j + 1,
            size: kids.length,
            expandable: false,
            group: c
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
  const isOpen = (key: string) => !!query().trim() || !collapsed().has(key);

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

  /** Accounts without groups get a placeholder line (not a tree item). */
  const emptyAccount = (r: Row) =>
    r.account && r.account.count === 0 && !query().trim() && isOpen(r.key);

  const selectedKey = () => {
    const sel = selectedGroupChat();
    return sel ? `g:${sel.accountId}:${sel.jid}` : null;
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
    const next = new Set(collapsed());
    if (open ?? next.has(key)) next.delete(key);
    else next.add(key);
    setCollapsedPersisted(next);
  };

  const focusItem = (key: string) => {
    setFocusKey(key);
    treeRef?.querySelector<HTMLElement>(`[data-key="${CSS.escape(key)}"]`)?.focus();
  };

  const activate = (r: Row) => {
    setFocusKey(r.key);
    if (r.group) {
      const ref = { accountId: r.group.account_id, jid: r.group.jid };
      if (!sameGroupChat(ref, selectedGroupChat())) selectGroupChat(ref);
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

  const collapseAll = () =>
    setCollapsedPersisted(
      new Set(
        allRows()
          .filter((r) => r.expandable)
          .map((r) => r.key)
      )
    );

  const refresh = () => fetchGroupChats(true);
  const refreshTitle = () =>
    anyConnected() ? 'Refresh group chats from WhatsApp' : 'No linked number is connected';

  const searchField = (
    <div class="search-input-wrap flex-1 min-w-0">
      <Search size={14} class="search-icon" />
      <input
        type="search"
        placeholder="Filter groups by subject…"
        aria-label="Filter groups by subject"
        class="search-input w-full! max-[900px]:h-10! max-[900px]:rounded-[10px]!"
        value={query()}
        onInput={(e) => setQuery(e.currentTarget.value)}
      />
    </div>
  );

  return (
    <section
      id={props.id}
      aria-label="Linked numbers and group chats"
      class={`card p-2.5 flex flex-col min-h-0 max-[900px]:bg-transparent! max-[900px]:border-none! max-[900px]:p-0 ${props.class ?? ''}`}
    >
      <div class="max-[900px]:hidden flex items-center justify-between gap-2 pl-1.5 pb-2">
        <h2 id="group-chat-tree-label" class="text-xs font-semibold text-text-main">
          Linked Numbers &amp; Groups
        </h2>
        <div class="flex items-center gap-0.5">
          <button
            type="button"
            class={ICON_BTN}
            aria-label={refreshTitle()}
            title={refreshTitle()}
            disabled={!anyConnected() || groupChatsRefreshing()}
            onClick={refresh}
          >
            <RefreshCw size={14} class={groupChatsRefreshing() ? 'animate-spin' : ''} />
          </button>
          <button
            type="button"
            class={ICON_BTN}
            aria-label="Collapse all"
            title="Collapse all"
            onClick={collapseAll}
          >
            <ChevronsDownUp size={14} />
          </button>
          <Show when={props.onCollapse}>
            {(collapse) => (
              <button
                type="button"
                class={ICON_BTN}
                data-panel-collapse
                aria-label="Collapse group list"
                title="Collapse group list"
                onClick={() => collapse()()}
              >
                <PanelLeftClose size={14} />
              </button>
            )}
          </Show>
        </div>
      </div>

      <div class="flex items-center gap-2 mb-2">
        {searchField}
        <button
          type="button"
          class="min-[901px]:hidden! w-10 h-10 p-0! shrink-0 rounded-[10px]! flex items-center justify-center bg-card! border! border-border-light! text-text-muted! hover:text-text-main! disabled:opacity-40 cursor-pointer outline-none focus-visible:ring-2 focus-visible:ring-accent/70"
          aria-label={refreshTitle()}
          title={refreshTitle()}
          disabled={!anyConnected() || groupChatsRefreshing()}
          onClick={refresh}
        >
          <RefreshCw size={16} class={groupChatsRefreshing() ? 'animate-spin' : ''} />
        </button>
      </div>

      <div class="flex-1 min-h-0 overflow-y-auto -mx-1 px-1">
        <Show
          when={groupChatsLoaded() || accounts().length > 0}
          fallback={<p class="px-2 py-3 text-xs text-text-muted">Loading group chats…</p>}
        >
          <Show
            when={visibleRows().length > 0}
            fallback={
              <Show
                when={query().trim()}
                fallback={
                  <div class="px-2 py-6 text-center space-y-3">
                    <p class="text-xs text-text-muted leading-relaxed">
                      No linked numbers yet. Link a WhatsApp number to see its group chats.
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
                <p class="px-2 py-3 text-xs text-text-muted">No groups match “{query().trim()}”.</p>
              </Show>
            }
          >
            <ul
              ref={treeRef}
              role="tree"
              aria-labelledby="group-chat-tree-label"
              class="space-y-0.5"
            >
              {/* Keyed by row key: the rows are rebuilt whenever the polled group list changes,
                  and an identity-keyed list would remount every row and reload its avatar. */}
              <For each={visibleRows()} keyed={(r) => r.key}>
                {(row) => {
                  const selected = () => row().key === selectedKey();
                  const left = () => !!row().group?.left_at;
                  const offline = () => !!row().account && !row().account!.online;
                  const iconInfo = () => {
                    const g = row().group;
                    return g ? groupIcon(g) : null;
                  };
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
                        aria-selected={row().group ? (selected() ? 'true' : 'false') : undefined}
                        tabindex={tabStop() === row().key ? 0 : -1}
                        title={
                          left()
                            ? `${groupTitle(row().group!)}: this number left the group (cached)`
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
                                class="font-mono font-normal tabular-nums text-[11px] text-text-muted"
                                title={`${a().count} group chat${a().count === 1 ? '' : 's'}`}
                              >
                                {a().count}
                              </span>
                            </>
                          )}
                        </Show>
                        <Show when={row().group}>
                          {(g) => {
                            const Icon = () => {
                              const I = iconInfo()!.icon;
                              return (
                                <I
                                  size={13}
                                  class={`shrink-0 ${selected() ? 'text-accent' : iconInfo()!.tone}`}
                                />
                              );
                            };
                            return (
                              <>
                                <span class="w-5 h-5 shrink-0 flex items-center justify-center">
                                  <GroupChatAvatar
                                    chat={{ accountId: g().account_id, jid: g().jid }}
                                    size={20}
                                    fallback={<Icon />}
                                  />
                                </span>
                                <span class="flex-1 min-w-0 truncate">{groupTitle(g())}</span>
                                <Show when={g().participant_count !== null}>
                                  <span
                                    class="font-mono font-normal tabular-nums text-[11px] text-text-muted"
                                    title={`${g().participant_count} members`}
                                  >
                                    {g().participant_count}
                                  </span>
                                </Show>
                              </>
                            );
                          }}
                        </Show>
                      </div>
                      <Show when={emptyAccount(row())}>
                        <p aria-hidden="true" class="pl-6 py-1.5 text-[11px] text-text-muted">
                          {row().account?.online ? 'No group chats' : 'No cached group chats'}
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
    </section>
  );
}
