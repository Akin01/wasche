import { createSignal, onCleanup, onSettled, Show, For } from 'solid-js';
import { Checkbox } from '@kobalte/core/checkbox';
import {
  contacts,
  contactsTotal,
  contactsArchiveTotal,
  contactsLoading,
  contactsHasMore,
  contactsSearchQuery,
  setContactsSearchQuery,
  selectedAccountForContacts,
  setSelectedAccountForContacts,
  selectedGroupForContacts,
  setSelectedGroupForContacts,
  contactGroups,
  fetchContactGroups,
  refreshContactsView,
  addContactsToGroup,
  removeContactsFromGroup,
  deleteContacts,
  createContactGroup,
  accounts,
  fetchContacts,
  syncContacts,
  setActiveModal,
  updateContactName,
  accountContactCounts
} from './store';
import { getAccountStatusState } from './types';
import type { Contact, GroupTag } from './types';
import { groupChipStyle, groupColor } from './groups';
import GroupTree from './GroupTree';
import DeviceTree, { type DeviceItem } from './DeviceTree';
import {
  Users,
  Search,
  RefreshCw,
  Send,
  Smartphone,
  ChevronDown,
  Check,
  Pencil,
  X,
  FileUp,
  Plus,
  Trash2,
  PanelLeftOpen
} from 'lucide-solid';
import { UserMinus } from '../icons';
import { MaskedPhone, phoneText } from './MaskedPhone';

const contactKey = (c: Contact) => c.jid || c.id || '';
const contactName = (c: Contact) =>
  c.full_name || c.first_name || c.push_name || c.business_name || 'Unknown contact';
/** Synced contacts often carry their number as the name; those are masked like any number. */
const looksLikePhone = (s: string) => /^\+?[\d\s().-]{7,}$/.test(s.trim());
/** "+<digits>" for real phone numbers; JID-shaped or missing values read as missing. */
const displayPhone = (c: Contact) => {
  const phone = c.phone_number;
  if (!phone || phone.includes('@')) return 'No phone number';
  return phone.startsWith('+') ? phone : `+${phone}`;
};

const MENU_CLASS =
  'absolute left-0 top-full mt-1.5 bg-card border border-border-light rounded-xl shadow-dropdown p-1.5 z-50 w-64 max-w-[calc(100vw-3rem)] max-h-72 overflow-y-auto animate-popover';
const MENU_ITEM_CLASS =
  'w-full px-2.5 py-2 text-xs! font-normal! rounded-lg! cursor-pointer flex items-center gap-2 text-text-main bg-transparent! hover:bg-[#202c33]! focus-visible:bg-[#202c33]! outline-none border-none! text-left';
const ROW_CHECKBOX_CONTROL =
  'w-4 h-4 rounded border border-border-light bg-card flex items-center justify-center cursor-pointer';

export default function ContactsView() {
  let searchTimer: number | undefined;
  const handleSearch = (q: string) => {
    setContactsSearchQuery(q);
    clearTimeout(searchTimer);
    searchTimer = window.setTimeout(() => {
      fetchContacts(q, selectedAccountForContacts(), false, selectedGroupForContacts());
    }, 250);
  };
  /**
   * One search field for both toolbar modes: it stays while rows are selected. `fluid` lets it
   * shrink with the space left beside the selection actions instead of forcing a second row.
   */
  const searchField = (fluid = false) => (
    <div class={`search-input-wrap min-w-0 ${fluid ? 'w-full' : 'basis-full sm:basis-auto'}`}>
      <Search size={14} class="search-icon" />
      <input
        type="search"
        placeholder="Search name or number"
        aria-label="Search contacts"
        class={`search-input w-full! ${fluid ? '' : 'sm:w-60!'}`}
        value={contactsSearchQuery()}
        onInput={(e) => handleSearch(e.currentTarget.value)}
      />
    </div>
  );
  const [editingJid, setEditingJid] = createSignal<string | null>(null);
  const [editingName, setEditingName] = createSignal('');

  const handleSaveEdit = async (jid: string) => {
    const newName = editingName().trim();
    if (!newName) {
      setEditingJid(null);
      return;
    }
    if (await updateContactName(jid, newName)) setEditingJid(null);
  };

  const handleTableScroll = (e: Event) => {
    const el = e.currentTarget as HTMLElement;
    if (el.scrollHeight - el.scrollTop - el.clientHeight < 140) {
      if (!contactsLoading() && contactsHasMore()) {
        fetchContacts(
          contactsSearchQuery(),
          selectedAccountForContacts(),
          true,
          selectedGroupForContacts()
        );
      }
    }
  };

  const [accountDropdownOpen, setAccountDropdownOpen] = createSignal(false);
  let dropdownWrapRef: HTMLDivElement | undefined;

  const [selectedIds, setSelectedIds] = createSignal<string[]>([]);
  const [bulkMenu, setBulkMenu] = createSignal<'assign' | 'remove' | null>(null);
  const [newGroupName, setNewGroupName] = createSignal('');
  const [bulkBusy, setBulkBusy] = createSignal(false);
  let bulkMenuRef: HTMLDivElement | undefined;

  onSettled(() => {
    // The contacts list is shared with the campaign picker, so reload with this page's filters.
    fetchContactGroups();
    refreshContactsView();
    const handleOutsideClick = (e: MouseEvent) => {
      if (dropdownWrapRef && !dropdownWrapRef.contains(e.target as Node)) {
        setAccountDropdownOpen(false);
      }
      if (bulkMenuRef && !bulkMenuRef.contains(e.target as Node)) {
        setBulkMenu(null);
      }
    };
    const handleEscape = (e: KeyboardEvent) => {
      if (e.key !== 'Escape') return;
      setAccountDropdownOpen(false);
      setBulkMenu(null);
    };
    document.addEventListener('mousedown', handleOutsideClick);
    document.addEventListener('keydown', handleEscape);
    return () => {
      document.removeEventListener('mousedown', handleOutsideClick);
      document.removeEventListener('keydown', handleEscape);
    };
  });

  interface AccountOption {
    value: string;
    label: string;
    phone?: string;
    isOnline?: boolean;
  }

  const accountOptions = (): AccountOption[] => [
    { value: 'all', label: 'All Accounts' },
    ...accounts().map((a) => {
      const status = getAccountStatusState(a.status);
      return {
        value: a.account_id,
        label: a.account_id,
        phone: a.phone_number ? `+${a.phone_number}` : undefined,
        isOnline: status === 'Connected'
      };
    })
  ];

  const handleAccountChange = (acc: string) => {
    if (acc === selectedAccountForContacts()) return;
    setSelectedAccountForContacts(acc);
    setSelectedIds([]);
    setBulkMenu(null);
    fetchContacts(contactsSearchQuery(), acc, false, selectedGroupForContacts());
  };

  /** Linked accounts with their contact counts (links of removed accounts are pruned server-side). */
  const devices = (): DeviceItem[] => {
    const counts = accountContactCounts();
    return accounts().map((a) => {
      const status = getAccountStatusState(a.status);
      return {
        id: a.account_id,
        count: counts[a.account_id] ?? 0,
        online: status === 'Connected',
        status
      };
    });
  };

  const handleGroupFilter = (groupId: number | null) => {
    if (groupId === selectedGroupForContacts()) return;
    setSelectedGroupForContacts(groupId);
    setSelectedIds([]);
    setBulkMenu(null);
    fetchContacts(contactsSearchQuery(), selectedAccountForContacts(), false, groupId);
  };

  const activeGroup = () =>
    contactGroups().find((g) => g.id === selectedGroupForContacts()) ?? null;

  // Group panel beside the table (lg and up): drag or arrow-key resizable, collapsible to a rail.
  // Width and collapsed state persist across reloads.
  const PANEL_WIDTH_KEY = 'wasche_group_panel_width';
  const PANEL_COLLAPSED_KEY = 'wasche_group_panel_collapsed';
  const PANEL_MIN = 180;
  const PANEL_MAX = 440;
  const PANEL_DEFAULT = 232;
  /** The table keeps at least this much room when the panel grows. */
  const TABLE_MIN = 520;
  let splitRef: HTMLDivElement | undefined;
  const readStored = (key: string) => {
    try {
      return localStorage.getItem(key);
    } catch {
      return null;
    }
  };
  const store = (key: string, value: string) => {
    try {
      localStorage.setItem(key, value);
    } catch {}
  };
  // Container width, tracked so the panel never squeezes the table when the window narrows.
  const [splitWidth, setSplitWidth] = createSignal(0);
  onSettled(() => {
    if (!splitRef) return;
    const observer = new ResizeObserver(([entry]) => setSplitWidth(entry.contentRect.width));
    observer.observe(splitRef);
    return () => observer.disconnect();
  });
  const panelMax = () =>
    splitWidth() > 0
      ? Math.max(PANEL_MIN, Math.min(PANEL_MAX, splitWidth() - TABLE_MIN))
      : PANEL_MAX;
  const clampPanel = (w: number) => Math.round(Math.min(panelMax(), Math.max(PANEL_MIN, w)));
  const [panelWidth, setPanelWidth] = createSignal(
    Math.min(PANEL_MAX, Math.max(PANEL_MIN, Number(readStored(PANEL_WIDTH_KEY)) || PANEL_DEFAULT))
  );
  const [panelCollapsed, setPanelCollapsedRaw] = createSignal(
    readStored(PANEL_COLLAPSED_KEY) === '1'
  );
  const [resizing, setResizing] = createSignal(false);
  // Collapse and expand slide the panel's width between the rail and the full panel (lg and up).
  // Both layers stay mounted while it moves so one can fade out as the other fades in.
  const PANEL_ANIM_MS = 280;
  /** Rail width (`lg:w-11`) plus the 16 px gap the resize handle leaves when expanded. */
  const RAIL_SLOT = 44 + 16;
  const [panelAnimating, setPanelAnimating] = createSignal(false);
  let panelAnimTimer: number | undefined;
  onCleanup(() => clearTimeout(panelAnimTimer));
  let railToggleRef: HTMLButtonElement | undefined;
  let panelRef: HTMLElement | undefined;
  const setPanelCollapsed = (collapsed: boolean) => {
    if (collapsed === panelCollapsed()) return;
    // Focus follows the toggle into the layer being shown, since the other one turns inert.
    const hadFocus = (collapsed ? panelRef : railToggleRef)?.contains(document.activeElement);
    if (
      window.matchMedia('(min-width: 1024px) and (prefers-reduced-motion: no-preference)').matches
    ) {
      setPanelAnimating(true);
      clearTimeout(panelAnimTimer);
      panelAnimTimer = window.setTimeout(() => setPanelAnimating(false), PANEL_ANIM_MS);
    }
    setPanelCollapsedRaw(collapsed);
    store(PANEL_COLLAPSED_KEY, collapsed ? '1' : '0');
    if (hadFocus) {
      requestAnimationFrame(() =>
        (collapsed
          ? railToggleRef
          : panelRef?.querySelector<HTMLElement>('[aria-label="Collapse groups panel"]')
        )?.focus()
      );
    }
  };
  const commitPanelWidth = (w: number) => {
    const next = clampPanel(w);
    setPanelWidth(next);
    store(PANEL_WIDTH_KEY, String(next));
  };

  let stopResize: (() => void) | undefined;
  onCleanup(() => stopResize?.());
  /** Last press on the handle; a second press within 400 ms resets the width. */
  let lastPress = { at: 0, x: 0 };
  const startResize = (e: PointerEvent) => {
    if (e.button !== 0) return;
    // preventDefault stops text selection while dragging, but also stops the browser from
    // counting clicks (no `dblclick`, `detail` stays 1), so double presses are detected here.
    e.preventDefault();
    const now = performance.now();
    if (now - lastPress.at < 400 && Math.abs(e.clientX - lastPress.x) < 4) {
      lastPress = { at: 0, x: 0 };
      commitPanelWidth(PANEL_DEFAULT);
      return;
    }
    lastPress = { at: now, x: e.clientX };
    const handle = e.currentTarget as HTMLElement;
    handle.setPointerCapture(e.pointerId);
    const startX = e.clientX;
    const startWidth = panelWidth();
    let latest = startWidth;
    setResizing(true);
    const { cursor, userSelect } = document.body.style;
    document.body.style.cursor = 'col-resize';
    document.body.style.userSelect = 'none';
    const move = (ev: PointerEvent) => {
      latest = startWidth + ev.clientX - startX;
      setPanelWidth(clampPanel(latest));
    };
    stopResize = () => {
      handle.removeEventListener('pointermove', move);
      handle.removeEventListener('pointerup', stopResize!);
      handle.removeEventListener('pointercancel', stopResize!);
      document.body.style.cursor = cursor;
      document.body.style.userSelect = userSelect;
      setResizing(false);
      stopResize = undefined;
      // Dragging well past the minimum collapses the panel, like a sidebar.
      if (latest < PANEL_MIN - 60) {
        setPanelWidth(startWidth);
        setPanelCollapsed(true);
      } else {
        commitPanelWidth(latest);
      }
    };
    handle.addEventListener('pointermove', move);
    handle.addEventListener('pointerup', stopResize);
    handle.addEventListener('pointercancel', stopResize);
  };
  const onResizeKey = (e: KeyboardEvent) => {
    const step = e.shiftKey ? 48 : 16;
    const actions: Record<string, () => void> = {
      ArrowLeft: () => commitPanelWidth(panelWidth() - step),
      ArrowRight: () => commitPanelWidth(panelWidth() + step),
      Home: () => commitPanelWidth(PANEL_MIN),
      End: () => commitPanelWidth(panelMax()),
      Enter: () => setPanelCollapsed(true)
    };
    const action = actions[e.key];
    if (!action) return;
    e.preventDefault();
    action();
  };

  const isAllSelected = () =>
    contacts().length > 0 && contacts().every((c) => selectedIds().includes(contactKey(c)));

  const toggleSelect = (id: string, checked: boolean) => {
    setSelectedIds((prev) => (checked ? [...prev, id] : prev.filter((x) => x !== id)));
  };

  /** Groups that at least one selected contact belongs to. */
  const removableGroups = (): GroupTag[] => {
    const ids = new Set(selectedIds());
    const found = new Map<number, GroupTag>();
    for (const c of contacts()) {
      if (!ids.has(contactKey(c))) continue;
      for (const g of c.groups || []) found.set(g.id, g);
    }
    return [...found.values()].sort((a, b) => a.name.localeCompare(b.name));
  };

  const runBulk = async (action: () => Promise<boolean>) => {
    if (bulkBusy()) return;
    setBulkMenu(null);
    setBulkBusy(true);
    const ok = await action();
    setBulkBusy(false);
    if (ok) setSelectedIds([]);
  };

  const assignToNewGroup = () => {
    const name = newGroupName().trim();
    if (!name) return;
    runBulk(async () => {
      const group = await createContactGroup(name);
      if (!group) return false;
      setNewGroupName('');
      return addContactsToGroup(group.id, selectedIds());
    });
  };

  const DELETE_NOTE =
    'They are removed from the contacts archive and from their groups. Recipients already queued in campaigns are kept. Contacts saved in a linked phone can come back on the next sync.';

  const confirmDeleteSelected = () => {
    const ids = selectedIds();
    if (ids.length === 0) return;
    setBulkMenu(null);
    setActiveModal({
      type: 'confirm',
      title: ids.length === 1 ? 'Delete contact' : `Delete ${ids.length} contacts`,
      message: `Delete ${ids.length} selected contact${ids.length === 1 ? '' : 's'}? ${DELETE_NOTE}`,
      onConfirm: () => runBulk(() => deleteContacts(ids))
    });
  };

  const confirmDeleteOne = (c: Contact) => {
    const key = contactKey(c);
    setActiveModal({
      type: 'confirm',
      title: 'Delete contact',
      message: `Delete ${contactName(c)}? ${DELETE_NOTE}`,
      onConfirm: async () => {
        if (await deleteContacts([key])) setSelectedIds((prev) => prev.filter((id) => id !== key));
      }
    });
  };

  const hasFilters = () =>
    contactsSearchQuery().trim() !== '' || selectedAccountForContacts() !== 'all';

  return (
    <div class="space-y-4">
      {/* Page header: identity on the left, page-level actions on the right */}
      <div class="card p-4 px-5 flex items-center justify-between flex-wrap gap-4">
        <div class="flex items-center gap-3 min-w-0">
          <div class="w-10 h-10 rounded-xl bg-[#202c33] border border-border-light flex items-center justify-center text-accent">
            <Users size={20} />
          </div>
          <div>
            <h2 class="text-sm font-bold text-text-main">WhatsApp Contacts Archive</h2>
            <p class="text-xs text-text-muted">
              Synced address book contacts and imported numbers across your linked accounts.
            </p>
          </div>
        </div>

        <div class="flex items-center gap-2.5">
          <button
            type="button"
            class="btn-secondary h-8 px-3 text-xs font-medium rounded-lg flex items-center gap-1.5 cursor-pointer"
            onClick={() => syncContacts()}
            title="Pull address book names from linked accounts"
          >
            <RefreshCw size={13} />
            <span>Sync</span>
          </button>
          <button
            type="button"
            class="btn-accent h-8 px-3 text-xs font-medium rounded-lg flex items-center gap-1.5 cursor-pointer"
            onClick={() => setActiveModal({ type: 'import_contacts' })}
          >
            <FileUp size={13} />
            <span>Import contacts</span>
          </button>
        </div>
      </div>

      <div ref={splitRef} class="flex flex-col gap-4 lg:flex-row lg:gap-0 lg:items-start">
        {/* Panel slot: its width slides between the rail and the panel; the layers share one grid cell. */}
        <div
          class={`lg:grid lg:grid-cols-1 lg:shrink-0 lg:self-start lg:sticky lg:top-4 lg:overflow-x-clip lg:w-(--slot-w) ${
            resizing()
              ? ''
              : 'lg:transition-[width] lg:duration-280 lg:ease-[cubic-bezier(0.2,0,0,1)] motion-reduce:transition-none'
          }`}
          style={{
            '--slot-w': `${panelCollapsed() ? RAIL_SLOT : clampPanel(panelWidth()) + 16}px`
          }}
        >
          <Show when={panelCollapsed() || panelAnimating()}>
            {/* Collapsed: a slim rail beside the table (a bar above it on smaller screens). */}
            <div
              inert={!panelCollapsed()}
              class={`card p-1.5 flex items-center gap-2 lg:flex-col lg:w-11 lg:[grid-area:1/1] lg:self-start transition-opacity duration-200 starting:opacity-0 ${
                panelCollapsed() ? 'opacity-100 delay-80' : 'opacity-0'
              }`}
            >
              <button
                ref={railToggleRef}
                type="button"
                class="w-8 h-8 p-0! shrink-0 rounded-md! flex items-center justify-center text-text-muted hover:text-text-main bg-transparent! hover:bg-[#2a3942]! border-none! cursor-pointer outline-none focus-visible:ring-2 focus-visible:ring-accent/70"
                aria-label="Expand groups panel"
                aria-expanded="false"
                aria-controls="contacts-group-panel"
                title="Expand groups panel"
                onClick={() => setPanelCollapsed(false)}
              >
                <PanelLeftOpen size={15} />
              </button>
              <span class="flex items-center gap-1.5 text-xs text-text-muted min-w-0 lg:[writing-mode:vertical-rl] lg:rotate-180 lg:py-1">
                <Show when={activeGroup()}>
                  {(g) => (
                    <span
                      class="w-2 h-2 rounded-[3px] shrink-0 ring-1 ring-inset ring-white/15"
                      style={{ background: groupColor(g()) }}
                    />
                  )}
                </Show>
                <span class="truncate lg:max-h-60">
                  {activeGroup()?.name ?? 'All contacts'}
                  {selectedAccountForContacts() !== 'all'
                    ? ` · ${selectedAccountForContacts()}`
                    : ''}
                </span>
              </span>
            </div>
          </Show>

          <Show when={!panelCollapsed() || panelAnimating()}>
            {/* Fixed width while the slot narrows, so the trees clip instead of rewrapping. */}
            <div
              inert={panelCollapsed()}
              class={`flex lg:[grid-area:1/1] lg:self-start transition-opacity duration-200 starting:opacity-0 ${
                panelCollapsed() ? 'opacity-0' : 'opacity-100 delay-60'
              }`}
            >
              {/* Group and device trees */}
              <aside
                ref={panelRef}
                id="contacts-group-panel"
                aria-label="Contact groups and devices"
                class="card p-2.5 flex flex-col flex-1 lg:flex-none max-h-96 overflow-y-auto lg:max-h-[calc(100vh-210px)] lg:shrink-0 lg:w-(--panel-w)"
                style={{ '--panel-w': `${clampPanel(panelWidth())}px` }}
              >
                <GroupTree
                  groups={contactGroups()}
                  selectedId={selectedGroupForContacts()}
                  onSelect={handleGroupFilter}
                  totalCount={contactsArchiveTotal()}
                  manageable
                  onCollapse={() => setPanelCollapsed(true)}
                />
                <div class="border-t border-[#2a3942] mt-2.5 pt-2.5 -mx-2.5 px-2.5">
                  <DeviceTree
                    devices={devices()}
                    selected={selectedAccountForContacts()}
                    onSelect={handleAccountChange}
                    totalCount={contactsArchiveTotal()}
                  />
                </div>
              </aside>

              {/* Resize handle: drag, or focus it and use arrow keys (Shift for bigger steps). */}
              <div
                role="separator"
                tabindex="0"
                aria-orientation="vertical"
                aria-label="Resize groups panel"
                aria-controls="contacts-group-panel"
                aria-valuemin={PANEL_MIN}
                aria-valuemax={panelMax()}
                aria-valuenow={clampPanel(panelWidth())}
                title="Drag to resize, double-click to reset"
                class="group/handle hidden lg:flex w-4 shrink-0 self-stretch justify-center cursor-col-resize outline-none touch-none"
                onPointerDown={startResize}
                onKeyDown={onResizeKey}
              >
                <span
                  class={`w-0.5 h-full rounded-full transition-colors ${
                    resizing()
                      ? 'bg-accent'
                      : 'bg-transparent group-hover/handle:bg-border-light group-focus-visible/handle:bg-accent'
                  }`}
                />
              </div>
            </div>
          </Show>
        </div>

        {/* Contacts Table */}
        <section class="card p-0 min-w-0 flex-1 flex flex-col" aria-label="Contacts">
          {/* List toolbar: context or bulk actions on the left, list filters on the right.
              Side padding matches the table cells, so the toolbar lines up with the columns below. */}
          <div
            class={`py-3 px-4 max-sm:px-2 border-b border-border flex items-center justify-between gap-3 flex-wrap text-xs text-text-muted min-h-14 rounded-t-[inherit] transition-colors ${
              selectedIds().length > 0 ? 'bg-[#00a884]/[0.06]' : ''
            }`}
          >
            <Show
              when={selectedIds().length > 0}
              fallback={
                <div class="flex items-center gap-2 min-w-0">
                  <Show
                    when={activeGroup()}
                    fallback={<Users size={14} class="text-text-muted shrink-0" />}
                  >
                    {(g) => (
                      <span
                        class="w-2.5 h-2.5 rounded-[3px] shrink-0"
                        style={{ background: groupColor(g()) }}
                      />
                    )}
                  </Show>
                  <h3 class="text-sm font-semibold text-text-main truncate">
                    {activeGroup()?.name ?? 'All contacts'}
                  </h3>
                  <Show when={selectedAccountForContacts() !== 'all'}>
                    <span class="h-6 pl-2 pr-0.5 rounded-md bg-[#202c33] border border-border-light text-[11px] text-text-main flex items-center gap-1.5 shrink-0 max-w-40">
                      <Smartphone size={11} class="text-text-muted shrink-0" />
                      <span class="truncate">{selectedAccountForContacts()}</span>
                      <button
                        type="button"
                        aria-label="Show contacts from all devices"
                        title="All devices"
                        class="w-5 h-5 p-0! rounded! flex items-center justify-center text-text-muted hover:text-text-main bg-transparent! hover:bg-[#2a3942]! border-none! cursor-pointer outline-none focus-visible:ring-2 focus-visible:ring-accent/70"
                        onClick={() => handleAccountChange('all')}
                      >
                        <X size={11} />
                      </button>
                    </span>
                  </Show>
                  <span class="tabular-nums shrink-0">
                    {contacts().length < contactsTotal()
                      ? `${contacts().length} of ${contactsTotal()} shown`
                      : `${contactsTotal()} contact${contactsTotal() === 1 ? '' : 's'}`}
                  </span>
                </div>
              }
            >
              <div
                class="@container relative flex items-center gap-2 flex-wrap flex-1 min-w-0"
                ref={bulkMenuRef}
              >
                {/* Selection: clear button and count, then the actions, delete apart on the right. */}
                <div class="flex items-center gap-1.5 shrink-0">
                  <button
                    type="button"
                    aria-label="Clear selection"
                    title="Clear selection"
                    class="w-8 h-8 p-0! -ml-2! rounded-lg! flex items-center justify-center text-text-muted hover:text-text-main bg-transparent! hover:bg-[#2a3942]! border-none! cursor-pointer outline-none focus-visible:ring-2 focus-visible:ring-accent/70"
                    onClick={() => setSelectedIds([])}
                  >
                    <X size={15} />
                  </button>
                  <span
                    class="text-sm font-semibold text-text-main tabular-nums"
                    aria-live="polite"
                  >
                    {selectedIds().length} selected
                  </span>
                </div>
                <span aria-hidden="true" class="hidden sm:block w-px h-5 bg-border-light mx-1" />
                {/* Below sm the menus anchor to the whole toolbar so they never run off-screen. */}
                <div class="sm:relative">
                  <button
                    type="button"
                    aria-haspopup="menu"
                    aria-expanded={bulkMenu() === 'assign' ? 'true' : 'false'}
                    disabled={bulkBusy()}
                    class="btn-accent h-8! px-3! text-xs! font-medium rounded-lg flex items-center gap-1.5 cursor-pointer"
                    onClick={() => setBulkMenu(bulkMenu() === 'assign' ? null : 'assign')}
                  >
                    <Plus size={12} />
                    <span>Add to group</span>
                    <ChevronDown size={12} />
                  </button>
                  <Show when={bulkMenu() === 'assign'}>
                    <div role="menu" aria-label="Add to group" class={MENU_CLASS}>
                      {/* The group being viewed is left out: its members are already in it. */}
                      <For each={contactGroups().filter((g) => g.id !== activeGroup()?.id)}>
                        {(g) => (
                          <button
                            type="button"
                            role="menuitem"
                            class={MENU_ITEM_CLASS}
                            onClick={() => runBulk(() => addContactsToGroup(g.id, selectedIds()))}
                          >
                            <span
                              class="w-2 h-2 rounded-[3px] shrink-0 ring-1 ring-inset ring-white/15"
                              style={{ background: groupColor(g) }}
                            />
                            <span class="flex-1 truncate">{g.name}</span>
                            <span class="tabular-nums text-text-muted">{g.member_count}</span>
                          </button>
                        )}
                      </For>
                      <div
                        class={`flex items-center gap-1.5 p-1 ${
                          contactGroups().some((g) => g.id !== activeGroup()?.id)
                            ? 'mt-1 pt-2 border-t border-border'
                            : ''
                        }`}
                      >
                        <input
                          class="flex-1 min-w-0 h-7 bg-[#0b141a] border border-border-light focus:border-accent rounded-md px-2 text-xs text-text-main placeholder-text-muted outline-none"
                          placeholder="New group name"
                          aria-label="New group name"
                          value={newGroupName()}
                          onInput={(e) => setNewGroupName(e.currentTarget.value)}
                          onKeyDown={(e) => {
                            if (e.key === 'Enter') assignToNewGroup();
                          }}
                        />
                        <button
                          type="button"
                          class="btn-accent h-7! px-2! text-[11px] font-medium rounded-md cursor-pointer"
                          disabled={newGroupName().trim() === ''}
                          onClick={assignToNewGroup}
                        >
                          Create
                        </button>
                      </div>
                    </div>
                  </Show>
                </div>

                <Show
                  when={activeGroup()}
                  fallback={
                    <Show when={removableGroups().length > 0}>
                      <div class="sm:relative">
                        <button
                          type="button"
                          aria-haspopup="menu"
                          aria-expanded={bulkMenu() === 'remove' ? 'true' : 'false'}
                          disabled={bulkBusy()}
                          class="btn-secondary h-8! px-3! text-xs! font-medium rounded-lg flex items-center gap-1.5 cursor-pointer"
                          onClick={() => setBulkMenu(bulkMenu() === 'remove' ? null : 'remove')}
                        >
                          <UserMinus size={13} />
                          <span>Remove from group</span>
                          <ChevronDown size={12} />
                        </button>
                        <Show when={bulkMenu() === 'remove'}>
                          <div role="menu" aria-label="Remove from group" class={MENU_CLASS}>
                            <For each={removableGroups()}>
                              {(g) => (
                                <button
                                  type="button"
                                  role="menuitem"
                                  class={MENU_ITEM_CLASS}
                                  onClick={() =>
                                    runBulk(() => removeContactsFromGroup(g.id, selectedIds()))
                                  }
                                >
                                  <span
                                    class="w-2 h-2 rounded-[3px] shrink-0 ring-1 ring-inset ring-white/15"
                                    style={{ background: groupColor(g) }}
                                  />
                                  <span class="truncate">{g.name}</span>
                                </button>
                              )}
                            </For>
                          </div>
                        </Show>
                      </div>
                    </Show>
                  }
                >
                  {(g) => (
                    <button
                      type="button"
                      aria-label={`Remove from ${g().name}`}
                      title={`Remove from ${g().name}`}
                      disabled={bulkBusy()}
                      class="btn-secondary h-8! px-3! text-xs! font-medium rounded-lg flex items-center gap-1.5 cursor-pointer"
                      onClick={() => runBulk(() => removeContactsFromGroup(g().id, selectedIds()))}
                    >
                      <UserMinus size={13} />
                      {/* Sized by the toolbar's own width (container query), not the window. */}
                      <span class="@3xl:hidden">Remove</span>
                      <span class="hidden @3xl:inline truncate max-w-40">
                        Remove from {g().name}
                      </span>
                    </button>
                  )}
                </Show>

                {/* Selecting keeps the search, so more contacts can be found and added to the
                    selection. The search takes the room left (240 px at most, about 100 px at
                    least) so the bar stays one row; it wraps below the actions only when even
                    that does not fit. */}
                <div class="ml-auto flex flex-1 basis-44 items-center justify-end gap-2 min-w-0">
                  {/* In a narrow bar this group sits on its own row, so the search fills it. */}
                  <div class="flex-1 min-w-24 max-w-60 @max-xl:max-w-none">{searchField(true)}</div>
                  <button
                    type="button"
                    disabled={bulkBusy()}
                    class="btn-danger h-8! px-3! text-xs! font-medium rounded-lg flex items-center gap-1.5 cursor-pointer shrink-0"
                    onClick={confirmDeleteSelected}
                  >
                    <Trash2 size={13} />
                    <span>Delete</span>
                  </button>
                </div>
              </div>
            </Show>
            {/* Hidden while it would be empty, so its gap does not push Delete off the row's right edge. */}
            <div
              class={`flex items-center gap-2 flex-wrap sm:ml-auto w-full sm:w-auto ${
                selectedIds().length > 0 && !contactsLoading() && !bulkBusy() ? 'hidden' : ''
              }`}
            >
              <Show when={contactsLoading() || bulkBusy()}>
                <span class="text-accent flex items-center gap-1 mr-1" role="status">
                  <RefreshCw size={12} class="animate-spin" />
                  {bulkBusy() ? 'Updating groups…' : 'Loading…'}
                </span>
              </Show>
              {/* While rows are selected the search lives beside Delete and the account filter
                  steps aside (changing account clears the selection). */}
              <Show when={selectedIds().length === 0}>
                {searchField()}

                {/* Account filter: the device tree does this while the side panel is open. */}
                <Show when={panelCollapsed()}>
                  <div class="relative basis-full sm:basis-auto sm:shrink-0" ref={dropdownWrapRef}>
                    <button
                      type="button"
                      aria-haspopup="listbox"
                      aria-expanded={accountDropdownOpen() ? 'true' : 'false'}
                      aria-label="Filter by account"
                      style={{ border: '1px solid #2a3942', background: '#182229' }}
                      class="h-8 px-3 rounded-lg text-xs text-text-main flex items-center justify-between gap-2.5 cursor-pointer hover:border-accent transition-colors focus:outline-none focus-visible:border-accent min-w-38.75"
                      onClick={() => setAccountDropdownOpen(!accountDropdownOpen())}
                    >
                      <div class="flex items-center gap-2 truncate">
                        {selectedAccountForContacts() === 'all' ? (
                          <Users size={13} class="text-accent shrink-0" />
                        ) : (
                          <Smartphone size={13} class="text-accent shrink-0" />
                        )}
                        <span class="font-medium text-text-main truncate">
                          {selectedAccountForContacts() === 'all'
                            ? 'All Accounts'
                            : selectedAccountForContacts()}
                        </span>
                      </div>
                      <ChevronDown
                        size={14}
                        class={`text-text-muted shrink-0 transition-transform duration-200 ${
                          accountDropdownOpen() ? 'rotate-180 text-accent' : ''
                        }`}
                      />
                    </button>

                    <Show when={accountDropdownOpen()}>
                      <div
                        role="listbox"
                        aria-label="Accounts"
                        class="absolute right-0 top-full mt-1.5 bg-card border border-border-light rounded-xl shadow-dropdown p-1.5 z-50 min-w-57.5 max-h-60 overflow-y-auto space-y-1 animate-popover"
                      >
                        <For each={accountOptions()}>
                          {(opt) => {
                            const isSelected = () => opt.value === selectedAccountForContacts();
                            const isAll = opt.value === 'all';
                            return (
                              <button
                                type="button"
                                role="option"
                                aria-selected={isSelected() ? 'true' : 'false'}
                                class={`w-full px-2.5 py-2 text-xs! font-normal! rounded-lg! cursor-pointer flex items-center justify-between transition-colors border-none! outline-none focus-visible:bg-[#202c33]! ${
                                  isSelected()
                                    ? 'bg-[#202c33]! text-accent'
                                    : 'bg-transparent! text-text-main hover:bg-[#202c33]!'
                                }`}
                                onClick={() => {
                                  handleAccountChange(opt.value);
                                  setAccountDropdownOpen(false);
                                }}
                              >
                                <div class="flex items-center gap-2.5 min-w-0 text-left">
                                  <div class="w-6 h-6 rounded-full bg-[#202c33] border border-border-light flex items-center justify-center text-[10.5px] font-bold text-accent shrink-0">
                                    {isAll ? (
                                      <Users size={12} />
                                    ) : (
                                      opt.label.charAt(0).toUpperCase()
                                    )}
                                  </div>
                                  <div class="min-w-0">
                                    <strong class="font-medium text-text-main block truncate">
                                      {opt.label}
                                    </strong>
                                    <span class="block text-[10px] text-text-muted font-mono truncate">
                                      {(opt.phone && phoneText(opt.phone)) ||
                                        (isAll ? 'All synced contacts' : 'WhatsApp Account')}
                                    </span>
                                  </div>
                                </div>
                                <div class="flex items-center gap-2 shrink-0">
                                  {!isAll && (
                                    <span
                                      class={`w-1.5 h-1.5 rounded-full ${
                                        opt.isOnline ? 'bg-accent' : 'bg-danger'
                                      }`}
                                      title={opt.isOnline ? 'Connected' : 'Disconnected'}
                                    />
                                  )}
                                  {isSelected() && <Check size={13} class="text-accent" />}
                                </div>
                              </button>
                            );
                          }}
                        </For>
                      </div>
                    </Show>
                  </div>
                </Show>
              </Show>
            </div>
          </div>

          <div
            class="table-responsive max-h-[calc(100vh-250px)] overflow-y-auto rounded-b-[16px]"
            onScroll={handleTableScroll}
          >
            {/* Fixed layout below md so long names truncate instead of pushing the actions off-screen. */}
            <table class="data-table table-fixed md:table-auto">
              <thead class="sticky top-0 bg-[#111b21] z-10 shadow-xs">
                <tr>
                  <th style={{ width: '40px', 'text-align': 'center' }}>
                    <Checkbox
                      checked={isAllSelected()}
                      onChange={(checked) =>
                        setSelectedIds(checked ? contacts().map(contactKey) : [])
                      }
                    >
                      <Checkbox.Input class="sr-only" aria-label="Select all loaded contacts" />
                      <Checkbox.Control class={ROW_CHECKBOX_CONTROL}>
                        <Checkbox.Indicator>
                          <Check size={11} class="text-accent" />
                        </Checkbox.Indicator>
                      </Checkbox.Control>
                    </Checkbox>
                  </th>
                  <th>Contact</th>
                  <th class="hidden md:table-cell">Phone number</th>
                  {/* JID derives from the phone number; shown only where it fits beside the tree. */}
                  <th class="hidden 2xl:table-cell">WhatsApp JID</th>
                  <th style={{ 'text-align': 'right', width: '140px' }}>
                    <span class="sr-only">Actions</span>
                  </th>
                </tr>
              </thead>
              <tbody>
                <Show
                  when={contacts().length > 0}
                  fallback={
                    <tr>
                      <td colspan="5" class="py-14">
                        <div class="max-w-sm mx-auto text-center space-y-3">
                          <Show
                            when={!contactsLoading()}
                            fallback={<p class="text-xs text-text-muted">Loading contacts…</p>}
                          >
                            <Show
                              when={hasFilters()}
                              fallback={
                                <Show
                                  when={activeGroup()}
                                  fallback={
                                    <p class="text-xs text-text-muted leading-relaxed">
                                      No contacts yet. Sync a linked account or import a spreadsheet
                                      to fill the archive.
                                    </p>
                                  }
                                >
                                  {(g) => (
                                    <>
                                      <p class="text-xs text-text-muted leading-relaxed">
                                        <strong class="text-text-main font-semibold">
                                          {g().name}
                                        </strong>{' '}
                                        has no members yet. Select contacts under All contacts and
                                        choose Add to group, or import a spreadsheet into this
                                        group.
                                      </p>
                                      <button
                                        type="button"
                                        class="btn-secondary h-8 px-3 text-xs font-medium rounded-lg cursor-pointer"
                                        onClick={() => handleGroupFilter(null)}
                                      >
                                        Show all contacts
                                      </button>
                                    </>
                                  )}
                                </Show>
                              }
                            >
                              <p class="text-xs text-text-muted leading-relaxed">
                                No contacts match the current search or account filter.
                              </p>
                              <button
                                type="button"
                                class="btn-secondary h-8 px-3 text-xs font-medium rounded-lg cursor-pointer"
                                onClick={() => {
                                  setSelectedAccountForContacts('all');
                                  handleSearch('');
                                }}
                              >
                                Clear filters
                              </button>
                            </Show>
                          </Show>
                        </div>
                      </td>
                    </tr>
                  }
                >
                  <For each={contacts()}>
                    {(c) => {
                      const key = contactKey(c);
                      const isSelected = () => selectedIds().includes(key);
                      return (
                        <tr class={isSelected() ? 'bg-[#202c33]/40' : ''}>
                          <td style={{ 'text-align': 'center' }}>
                            <Checkbox
                              checked={isSelected()}
                              onChange={(checked) => toggleSelect(key, checked)}
                            >
                              <Checkbox.Input
                                class="sr-only"
                                aria-label={`Select ${contactName(c)}`}
                              />
                              <Checkbox.Control class={ROW_CHECKBOX_CONTROL}>
                                <Checkbox.Indicator>
                                  <Check size={11} class="text-accent" />
                                </Checkbox.Indicator>
                              </Checkbox.Control>
                            </Checkbox>
                          </td>
                          <td>
                            <div class="flex items-center gap-2.5">
                              <div class="relative w-8 h-8 shrink-0">
                                <img
                                  src={
                                    c.avatar_url ||
                                    `/api/contacts/${encodeURIComponent(key)}/avatar-image`
                                  }
                                  alt=""
                                  width="32"
                                  height="32"
                                  loading="lazy"
                                  referrerpolicy="no-referrer"
                                  class="w-8 h-8 rounded-full object-cover shrink-0 border border-border-light"
                                  onError={(e) => {
                                    e.currentTarget.style.display = 'none';
                                    const next = e.currentTarget
                                      .nextElementSibling as HTMLElement | null;
                                    if (next) next.style.display = 'flex';
                                  }}
                                />
                                <div
                                  style={{ display: 'none' }}
                                  aria-hidden="true"
                                  class="w-8 h-8 rounded-full bg-[#202c33] border border-border-light items-center justify-center text-xs font-bold text-accent shrink-0"
                                >
                                  {(
                                    c.full_name ||
                                    c.first_name ||
                                    c.push_name ||
                                    c.phone_number ||
                                    'U'
                                  )
                                    .charAt(0)
                                    .toUpperCase()}
                                </div>
                              </div>
                              <div class="flex-1 min-w-0 md:min-w-44">
                                <Show
                                  when={editingJid() === key}
                                  fallback={
                                    <strong class="text-xs text-text-main block truncate">
                                      {looksLikePhone(contactName(c)) ? (
                                        <MaskedPhone value={contactName(c)} />
                                      ) : (
                                        contactName(c)
                                      )}
                                    </strong>
                                  }
                                >
                                  <div class="flex items-center gap-1.5">
                                    <input
                                      type="text"
                                      aria-label={`Name for ${contactName(c)}`}
                                      class="bg-[#111b21] border border-accent rounded-lg px-2 py-0.5 text-xs text-text-main focus:outline-none focus:ring-1 focus:ring-accent min-w-35"
                                      value={editingName()}
                                      onInput={(e) => setEditingName(e.currentTarget.value)}
                                      onKeyDown={(e) => {
                                        if (e.key === 'Enter') handleSaveEdit(key);
                                        if (e.key === 'Escape') setEditingJid(null);
                                      }}
                                      autofocus
                                    />
                                    <button
                                      type="button"
                                      aria-label="Save name"
                                      style={{ border: 'none', background: 'transparent' }}
                                      class="text-accent hover:text-[#06cf9c] cursor-pointer p-1"
                                      onClick={() => handleSaveEdit(key)}
                                    >
                                      <Check size={13} />
                                    </button>
                                    <button
                                      type="button"
                                      aria-label="Cancel editing"
                                      style={{ border: 'none', background: 'transparent' }}
                                      class="text-text-muted hover:text-text-main cursor-pointer p-1"
                                      onClick={() => setEditingJid(null)}
                                    >
                                      <X size={13} />
                                    </button>
                                  </div>
                                </Show>
                                <span class="md:hidden block text-[11px] font-mono text-accent truncate">
                                  <MaskedPhone value={displayPhone(c)} />
                                </span>
                                <Show when={c.business_name}>
                                  <span class="text-[10px] text-text-muted block truncate">
                                    {c.business_name}
                                  </span>
                                </Show>
                                <Show when={(c.groups || []).length > 0}>
                                  <div class="flex items-center gap-1 flex-wrap mt-1">
                                    {/* Every group the contact is in; the one being viewed comes first. */}
                                    <For
                                      each={[...(c.groups || [])].sort(
                                        (a, b) =>
                                          Number(b.id === selectedGroupForContacts()) -
                                          Number(a.id === selectedGroupForContacts())
                                      )}
                                    >
                                      {(g) => {
                                        const current = () => g.id === selectedGroupForContacts();
                                        return (
                                          <button
                                            type="button"
                                            aria-current={current() ? 'true' : undefined}
                                            class={`h-4.5 px-1.5! gap-0! rounded-md! text-[10px]! font-medium flex items-center min-w-0 max-w-full outline-none focus-visible:ring-2 focus-visible:ring-accent/70 ${
                                              current() ? 'cursor-default' : 'cursor-pointer'
                                            }`}
                                            style={groupChipStyle(g)}
                                            title={
                                              current() ? `Viewing ${g.name}` : `Show ${g.name}`
                                            }
                                            onClick={() => handleGroupFilter(g.id)}
                                          >
                                            <span class="truncate">{g.name}</span>
                                          </button>
                                        );
                                      }}
                                    </For>
                                  </div>
                                </Show>
                              </div>
                            </div>
                          </td>
                          <td class="hidden md:table-cell">
                            <span class="text-xs font-mono text-accent">
                              <MaskedPhone value={displayPhone(c)} />
                            </span>
                          </td>
                          <td class="hidden 2xl:table-cell">
                            <span class="text-xs font-mono text-text-muted">
                              <MaskedPhone value={c.jid} />
                            </span>
                          </td>
                          <td style={{ 'text-align': 'right' }}>
                            <div class="flex items-center justify-end gap-1.5">
                              <button
                                type="button"
                                class="token-chip-btn"
                                aria-label={`Edit name of ${contactName(c)}`}
                                title="Edit name"
                                onClick={() => {
                                  setEditingName(c.full_name || c.first_name || c.push_name || '');
                                  setEditingJid(key);
                                }}
                              >
                                <Pencil size={13} />
                              </button>
                              <button
                                type="button"
                                class="token-chip-btn"
                                aria-label={`Message ${contactName(c)}`}
                                title="Send a direct message"
                                onClick={() =>
                                  setActiveModal({
                                    type: 'direct_message',
                                    jid: c.jid,
                                    name: c.full_name || c.phone_number || c.jid
                                  })
                                }
                              >
                                <Send size={13} />
                              </button>
                              <button
                                type="button"
                                class="token-chip-btn hover:text-[#f15c6d]!"
                                aria-label={`Delete ${contactName(c)}`}
                                title="Delete contact"
                                onClick={() => confirmDeleteOne(c)}
                              >
                                <Trash2 size={13} />
                              </button>
                            </div>
                          </td>
                        </tr>
                      );
                    }}
                  </For>
                </Show>
              </tbody>
            </table>
          </div>

          <Show when={contactsLoading() && contacts().length > 0}>
            <div class="p-3 text-center text-xs text-accent flex items-center justify-center gap-1.5 border-t border-border">
              <RefreshCw size={12} class="animate-spin" />
              <span>Loading more contacts…</span>
            </div>
          </Show>
          {/* Only worth saying once more than one page was loaded by scrolling. */}
          <Show when={!contactsHasMore() && contacts().length > 50}>
            <div class="p-3 text-center text-xs text-text-muted border-t border-border">
              All {contactsTotal()} contacts loaded
            </div>
          </Show>
        </section>
      </div>
    </div>
  );
}
