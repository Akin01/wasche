import { createSignal, createMemo, Show, For, onSettled } from 'solid-js';
import type { Contact } from '../types';
import { getAccountStatusState } from '../types';
import {
  accounts,
  contacts,
  contactsTotal,
  contactsLoading,
  contactsHasMore,
  contactGroups,
  contactsArchiveTotal,
  fetchContactGroups,
  fetchContacts,
  fetchAllContacts,
  selectedCampaignDetails,
  addRecipients,
  addGroupToCampaign,
  showToast
} from '../store';
import { groupChipStyle } from '../groups';
import GroupTree from '../GroupTree';
import { Search, Users, Smartphone, ChevronDown, Check, RefreshCw, Layers } from '../../icons';
import { MaskedPhone, phoneText } from '../MaskedPhone';

export default function AddContactsModal(props: { campaignId: number; onClose: () => void }) {
  const [selectedContactsMap, setSelectedContactsMap] = createSignal<Record<string, Contact>>({});
  const [contactSearchFilter, setContactSearchFilter] = createSignal('');
  const [selectedAccountFilter, setSelectedAccountFilter] = createSignal('all');
  const [selectedGroupFilter, setSelectedGroupFilter] = createSignal<number | null>(null);
  const [queueingGroup, setQueueingGroup] = createSignal(false);
  const [accountDropdownOpen, setAccountDropdownOpen] = createSignal(false);
  let dropdownWrapRef: HTMLDivElement | undefined;
  let searchTimer: ReturnType<typeof setTimeout> | undefined;

  // Virtual list: fixed-height rows, so the rows in view follow from the scroll offset alone.
  const ROW_H = 56;
  const OVERSCAN = 6;
  let listRef: HTMLDivElement | undefined;
  const [scrollTop, setScrollTop] = createSignal(0);
  const [viewportH, setViewportH] = createSignal(420);
  const startIndex = createMemo(() => Math.max(0, Math.floor(scrollTop() / ROW_H) - OVERSCAN));
  const endIndex = createMemo(() =>
    Math.min(contacts().length, Math.ceil((scrollTop() + viewportH()) / ROW_H) + OVERSCAN)
  );
  const windowRange = () => ({ start: startIndex(), end: endIndex() });
  const visibleContacts = createMemo(() => contacts().slice(startIndex(), endIndex()));
  /** New filters load a new first page; start it from the top. */
  const resetScroll = () => {
    if (listRef) listRef.scrollTop = 0;
    setScrollTop(0);
  };

  onSettled(() => {
    // The contacts list is shared with the Contacts page, so always load with this picker's filters.
    fetchContacts('', 'all', false, null);
    let resize: ResizeObserver | undefined;
    if (listRef) {
      resize = new ResizeObserver(([entry]) => setViewportH(entry.contentRect.height || 420));
      resize.observe(listRef);
    }
    fetchContactGroups();
    const handleOutsideClick = (e: MouseEvent) => {
      const target = e.target as Node;
      if (dropdownWrapRef && !dropdownWrapRef.contains(target)) {
        setAccountDropdownOpen(false);
      }
    };
    document.addEventListener('mousedown', handleOutsideClick);
    return () => {
      document.removeEventListener('mousedown', handleOutsideClick);
      resize?.disconnect();
    };
  });

  const onSearchInput = (val: string) => {
    setContactSearchFilter(val);
    if (searchTimer) clearTimeout(searchTimer);
    searchTimer = setTimeout(() => {
      resetScroll();
      fetchContacts(val, selectedAccountFilter(), false, selectedGroupFilter());
    }, 250);
  };

  const onAccountSelect = (acc: string) => {
    setSelectedAccountFilter(acc);
    resetScroll();
    fetchContacts(contactSearchFilter(), acc, false, selectedGroupFilter());
  };

  const onGroupSelect = (groupId: number | null) => {
    setSelectedGroupFilter(groupId);
    resetScroll();
    fetchContacts(contactSearchFilter(), selectedAccountFilter(), false, groupId);
  };

  const activeGroup = () => contactGroups().find((g) => g.id === selectedGroupFilter()) || null;

  const handleQueueGroup = async () => {
    const group = activeGroup();
    if (!group || queueingGroup()) return;
    setQueueingGroup(true);
    await addGroupToCampaign(props.campaignId, group);
    setQueueingGroup(false);
  };

  const handleScroll = (e: Event) => {
    const target = e.currentTarget as HTMLElement;
    setScrollTop(target.scrollTop);
    if (target.scrollHeight - target.scrollTop - target.clientHeight < ROW_H * 4) {
      if (!contactsLoading() && contactsHasMore()) {
        fetchContacts(contactSearchFilter(), selectedAccountFilter(), true, selectedGroupFilter());
      }
    }
  };

  const digits = (s: string | null | undefined) => (s || '').replace(/\D/g, '');
  /** JIDs and phone digits already queued in this campaign, for O(1) "Added" checks per row. */
  const addedKeys = createMemo(() => {
    const keys = new Set<string>();
    for (const r of selectedCampaignDetails()?.recent_recipients || []) {
      if (r.jid) keys.add(r.jid);
      const d = digits(r.phone_number);
      if (d) keys.add(d);
    }
    return keys;
  });
  const isAlreadyAdded = (c: Contact) => {
    const keys = addedKeys();
    return (
      keys.has(c.jid) || keys.has(digits(c.phone_number)) || keys.has(digits(c.jid.split('@')[0]))
    );
  };

  const toggleContact = (c: Contact) => {
    const map = { ...selectedContactsMap() };
    if (map[c.jid]) delete map[c.jid];
    else map[c.jid] = c;
    setSelectedContactsMap(map);
  };

  // "Select all" covers every contact matching the current search, account and group, not just
  // the rows loaded so far; the matching JIDs are remembered so the button can offer to undo it.
  const filterKey = () =>
    JSON.stringify([contactSearchFilter(), selectedAccountFilter(), selectedGroupFilter()]);
  const [allMatching, setAllMatching] = createSignal<{ key: string; jids: string[] } | null>(null);
  const [selectingAll, setSelectingAll] = createSignal(false);
  const isAllSelected = createMemo(() => {
    const m = allMatching();
    if (!m || m.key !== filterKey() || m.jids.length === 0) return false;
    const map = selectedContactsMap();
    return m.jids.every((j) => !!map[j]);
  });

  const toggleSelectAll = async () => {
    const m = allMatching();
    if (m && isAllSelected()) {
      const map = { ...selectedContactsMap() };
      for (const j of m.jids) delete map[j];
      setSelectedContactsMap(map);
      return;
    }
    const key = filterKey();
    setSelectingAll(true);
    try {
      const list = (
        await fetchAllContacts(
          contactSearchFilter(),
          selectedAccountFilter(),
          selectedGroupFilter()
        )
      ).filter((c) => !isAlreadyAdded(c));
      const map = { ...selectedContactsMap() };
      for (const c of list) map[c.jid] = c;
      setSelectedContactsMap(map);
      setAllMatching({ key, jids: list.map((c) => c.jid) });
    } catch (e: unknown) {
      showToast(`Could not select all: ${e instanceof Error ? e.message : String(e)}`, 'error');
    } finally {
      setSelectingAll(false);
    }
  };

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

  const selectedCount = () => Object.keys(selectedContactsMap()).length;

  return (
    <div class="space-y-3.5">
      {/* Search and Account Filter Bar */}
      <div class="flex flex-col sm:flex-row sm:items-center gap-2.5">
        <div class="search-input-wrap flex-1 min-w-0">
          <Search size={14} class="search-icon" />
          <input
            type="text"
            placeholder="Search name, number or JID"
            class="search-input w-full!"
            aria-label="Search contacts"
            value={contactSearchFilter()}
            onInput={(e) => onSearchInput(e.currentTarget.value)}
          />
        </div>

        {/* Account Filter Custom Dropdown */}
        <div class="relative sm:shrink-0" ref={dropdownWrapRef}>
          <button
            type="button"
            style={{ border: '1px solid #2a3942', background: '#111b21' }}
            class="h-8 px-3 rounded-lg text-xs text-[#e9edef] flex items-center justify-between gap-2.5 cursor-pointer hover:border-[#00a884] transition-colors focus:outline-none focus:border-[#00a884] min-w-[150px]"
            onClick={() => setAccountDropdownOpen(!accountDropdownOpen())}
          >
            <div class="flex items-center gap-2 truncate">
              {selectedAccountFilter() === 'all' ? (
                <Users size={13} class="text-[#00a884] shrink-0" />
              ) : (
                <Smartphone size={13} class="text-[#00a884] shrink-0" />
              )}
              <span class="font-medium text-[#e9edef] truncate">
                {selectedAccountFilter() === 'all' ? 'All Accounts' : selectedAccountFilter()}
              </span>
            </div>
            <ChevronDown
              size={14}
              class={`text-[#8696a0] shrink-0 transition-transform duration-200 ${
                accountDropdownOpen() ? 'rotate-180 text-[#00a884]' : ''
              }`}
            />
          </button>

          <Show when={accountDropdownOpen()}>
            <div class="absolute right-0 top-full mt-1.5 bg-[#182229] border border-[#2a3942] rounded-xl shadow-dropdown p-1.5 z-50 min-w-[230px] max-h-[240px] overflow-y-auto space-y-1 animate-popover">
              <For each={accountOptions()}>
                {(opt) => {
                  const isSelected = () => opt.value === selectedAccountFilter();
                  const isAll = opt.value === 'all';
                  return (
                    <div
                      class={`px-2.5 py-2 text-xs rounded-lg cursor-pointer flex items-center justify-between transition-colors ${
                        isSelected()
                          ? 'bg-[#202c33] text-[#00a884]'
                          : 'text-[#e9edef] hover:bg-[#202c33]'
                      }`}
                      onClick={() => {
                        onAccountSelect(opt.value);
                        setAccountDropdownOpen(false);
                      }}
                    >
                      <div class="flex items-center gap-2.5 min-w-0">
                        {isAll ? (
                          <div class="w-6 h-6 rounded-full bg-[#202c33] border border-[#2a3942] flex items-center justify-center text-[#00a884] shrink-0">
                            <Users size={12} />
                          </div>
                        ) : (
                          <div class="w-6 h-6 rounded-full bg-[#202c33] border border-[#2a3942] flex items-center justify-center text-[10.5px] font-bold text-[#00a884] shrink-0">
                            {opt.label.charAt(0).toUpperCase()}
                          </div>
                        )}
                        <div class="min-w-0">
                          <strong class="font-medium text-[#e9edef] block truncate">
                            {opt.label}
                          </strong>
                          <span class="block text-[10px] text-[#8696a0] font-mono truncate">
                            {(opt.phone && phoneText(opt.phone)) ||
                              (isAll ? 'All synced contacts' : 'WhatsApp Account')}
                          </span>
                        </div>
                      </div>
                      <div class="flex items-center gap-2 shrink-0">
                        {!isAll && (
                          <span
                            class={`w-1.5 h-1.5 rounded-full ${
                              opt.isOnline ? 'bg-[#00a884]' : 'bg-[#f15c6d]'
                            }`}
                          />
                        )}
                        {isSelected() && <Check size={13} class="text-[#00a884]" />}
                      </div>
                    </div>
                  );
                }}
              </For>
            </div>
          </Show>
        </div>
      </div>

      <div class="grid gap-3 sm:grid-cols-[210px_minmax(0,1fr)] items-start">
        <aside
          aria-label="Filter by group"
          class="rounded-xl border border-[#2a3942] bg-[#111b21] p-2 flex flex-col max-h-48 sm:max-h-[min(470px,58vh)]"
        >
          <GroupTree
            groups={contactGroups()}
            selectedId={selectedGroupFilter()}
            onSelect={onGroupSelect}
            totalCount={contactsArchiveTotal()}
            emptyHint="No groups yet. Create groups on the Contacts page."
          />
        </aside>

        <div class="min-w-0 space-y-2.5">
          {/* Quick Action & Count Strip */}
          <div class="flex items-center justify-between gap-2 flex-wrap text-xs px-1 text-[#8696a0]">
            <div class="flex items-center gap-2">
              <span>
                Showing {contacts().length} of {contactsTotal()} contacts
              </span>
              <Show when={contactsLoading()}>
                <span class="text-[#00a884] flex items-center gap-1 text-[11px]">
                  <RefreshCw size={11} class="animate-spin" /> Loading...
                </span>
              </Show>
            </div>
            <div class="flex flex-wrap items-center gap-2">
              <Show when={activeGroup()}>
                {(group) => (
                  <button
                    type="button"
                    class="btn-accent h-7 px-2.5 text-xs font-medium rounded-lg flex items-center gap-1.5 cursor-pointer"
                    disabled={queueingGroup() || group().member_count === 0}
                    title={`Queue every member of "${group().name}" into this campaign`}
                    onClick={handleQueueGroup}
                  >
                    <Layers size={12} />
                    <span>
                      {queueingGroup()
                        ? 'Queueing...'
                        : `Add whole group (${group().member_count})`}
                    </span>
                  </button>
                )}
              </Show>
              <button
                type="button"
                aria-pressed={isAllSelected() ? 'true' : 'false'}
                disabled={selectingAll() || contactsTotal() === 0}
                title={
                  isAllSelected()
                    ? 'Clear every contact this filter selected'
                    : 'Select every contact matching the search, account and group, loaded or not'
                }
                style={{ border: '1px solid #2a3942', background: '#182229' }}
                class="h-7 px-2.5 text-xs font-medium rounded-lg flex items-center gap-1.5 cursor-pointer hover:border-[#00a884] hover:text-[#00a884] text-[#e9edef] transition-colors select-none disabled:opacity-60 disabled:cursor-default outline-none focus-visible:ring-2 focus-visible:ring-[#00a884]/60"
                onClick={toggleSelectAll}
              >
                <Show
                  when={!selectingAll()}
                  fallback={<RefreshCw size={12} class="animate-spin text-[#00a884]" />}
                >
                  <Check size={12} class={isAllSelected() ? 'text-[#00a884]' : 'text-[#8696a0]'} />
                </Show>
                <span class="tabular-nums">
                  {selectingAll()
                    ? 'Selecting…'
                    : isAllSelected()
                      ? 'Deselect all'
                      : `Select all ${contactsTotal().toLocaleString()}`}
                </span>
              </button>
            </div>
          </div>

          {/* Contacts list: virtualized (only the rows in view, plus a margin, are in the DOM),
              with the next page loading as the end comes into view. */}
          <div
            ref={listRef}
            aria-label="Contacts"
            class="max-h-[min(420px,52vh)] overflow-y-auto overscroll-contain border border-[#2a3942] rounded-xl bg-[#111b21]"
            onScroll={handleScroll}
          >
            <Show
              when={contacts().length > 0}
              fallback={
                <div class="text-center py-12 text-[#8696a0] text-xs">
                  {contactsLoading() ? 'Loading contacts from archive...' : 'No contacts found.'}
                </div>
              }
            >
              <div class="relative" style={{ height: `${contacts().length * ROW_H}px` }}>
                <div
                  class="absolute inset-x-0 top-0"
                  style={{ transform: `translateY(${windowRange().start * ROW_H}px)` }}
                >
                  <For each={visibleContacts()}>
                    {(c) => {
                      const added = () => isAlreadyAdded(c);
                      const isSelected = () => !!selectedContactsMap()[c.jid];
                      const name = c.full_name || c.first_name || c.push_name || 'Unknown Contact';
                      return (
                        // A label around a native checkbox: the whole row toggles, Tab and Space
                        // work. Rows have a fixed height so the window math stays exact.
                        <label
                          class={`relative h-14 px-3 flex items-center gap-3 text-xs border-b border-[#2a3942]/50 transition-colors ${
                            added()
                              ? 'opacity-40 cursor-not-allowed bg-[#141f26]'
                              : isSelected()
                                ? 'bg-[#202c33]/40 hover:bg-[#202c33]/80 cursor-pointer'
                                : 'hover:bg-[#202c33]/80 cursor-pointer'
                          }`}
                        >
                          <Show
                            when={!added()}
                            fallback={
                              <span class="text-[10px] text-[#8696a0] bg-[#182229] border border-[#2a3942] px-1.5 py-0.5 rounded-full font-medium shrink-0">
                                Added
                              </span>
                            }
                          >
                            <input
                              type="checkbox"
                              class="sr-only peer"
                              aria-label={`Select ${name}`}
                              checked={isSelected()}
                              onChange={() => toggleContact(c)}
                            />
                            <span
                              aria-hidden="true"
                              class="w-4 h-4 rounded border border-[#2a3942] bg-[#182229] flex items-center justify-center shrink-0 peer-focus-visible:ring-2 peer-focus-visible:ring-[#00a884]/60"
                            >
                              <Show when={isSelected()}>
                                <Check size={11} class="text-[#00a884]" />
                              </Show>
                            </span>
                          </Show>

                          {/* Avatar, falling back to the initial when there is no picture */}
                          <div class="relative w-8 h-8 shrink-0">
                            <img
                              src={
                                c.avatar_url ||
                                `/api/contacts/${encodeURIComponent(c.jid || c.id || '')}/avatar-image`
                              }
                              alt=""
                              loading="lazy"
                              decoding="async"
                              referrerpolicy="no-referrer"
                              class="w-8 h-8 rounded-full object-cover border border-[#2a3942] shrink-0"
                              onError={(e) => {
                                e.currentTarget.style.display = 'none';
                                const next = e.currentTarget
                                  .nextElementSibling as HTMLElement | null;
                                if (next) next.style.display = 'flex';
                              }}
                            />
                            <div
                              style={{ display: 'none' }}
                              class="w-8 h-8 rounded-full bg-[#202c33] border border-[#2a3942] items-center justify-center text-xs font-bold text-[#00a884] shrink-0"
                            >
                              {(c.full_name || c.first_name || c.push_name || c.phone_number || 'U')
                                .charAt(0)
                                .toUpperCase()}
                            </div>
                          </div>

                          {/* Name with business and group tags on one line, numbers below */}
                          <div class="min-w-0 flex-1">
                            <div class="flex items-center gap-1.5 min-w-0 overflow-hidden">
                              {/* The name keeps most of the line; tags shrink and clip after it. */}
                              <strong class="text-xs text-[#e9edef] truncate shrink-0 max-w-[65%]">
                                {name}
                              </strong>
                              <Show when={c.business_name}>
                                <span class="text-[10px] text-[#8696a0] px-1.5 rounded bg-[#202c33] border border-[#2a3942] min-w-0 max-w-32 truncate">
                                  {c.business_name}
                                </span>
                              </Show>
                              <For each={c.groups || []}>
                                {(g) => (
                                  <span
                                    class="h-4.5 px-1.5 rounded-md text-[10px] font-medium flex items-center min-w-0 max-w-32"
                                    style={groupChipStyle(g)}
                                  >
                                    <span class="truncate">{g.name}</span>
                                  </span>
                                )}
                              </For>
                            </div>
                            <div class="flex items-center gap-1.5 mt-0.5 min-w-0 whitespace-nowrap overflow-hidden">
                              <span class="text-xs font-mono text-[#00a884]">
                                <MaskedPhone
                                  value={
                                    c.phone_number
                                      ? c.phone_number.startsWith('+')
                                        ? c.phone_number
                                        : `+${c.phone_number}`
                                      : c.jid.split('@')[0]
                                  }
                                />
                              </span>
                              <span class="text-[10.5px] font-mono text-[#8696a0] truncate">
                                &bull; <MaskedPhone value={c.jid} />
                              </span>
                            </div>
                          </div>
                        </label>
                      );
                    }}
                  </For>
                </div>
              </div>
            </Show>

            {/* Infinite Scroll Indicator at Bottom */}
            <Show when={contactsLoading() && contacts().length > 0}>
              <div class="p-3 text-center text-xs text-[#00a884] flex items-center justify-center gap-1.5">
                <RefreshCw size={12} class="animate-spin" /> Loading more contacts...
              </div>
            </Show>
            <Show when={!contactsHasMore() && contacts().length > 0}>
              <div class="p-2.5 text-center text-[11px] text-[#8696a0]">
                All {contactsTotal()} contacts loaded
              </div>
            </Show>
          </div>
        </div>
      </div>

      {/* Modal Footer */}
      <div class="modal-footer flex justify-between items-center">
        <div class="flex items-center gap-2">
          <span class="text-xs font-medium text-[#e9edef]">{selectedCount()} selected</span>
          <Show when={selectedCount() > 0}>
            <button
              type="button"
              class="h-6 px-2.5 text-[11px] font-medium text-[#8696a0] hover:text-[#f15c6d] hover:border-[#f15c6d]/40 hover:bg-[#f15c6d]/10 rounded-md transition-colors cursor-pointer flex items-center justify-center"
              onClick={() => setSelectedContactsMap({})}
            >
              Clear selection
            </button>
          </Show>
        </div>
        <div class="ml-auto flex items-center gap-2.5">
          <button
            class="btn-cancel h-8 px-3.5 text-xs font-medium rounded-lg cursor-pointer"
            onClick={props.onClose}
          >
            Cancel
          </button>
          <button
            class="btn-accent h-8 px-3.5 text-xs font-medium rounded-lg cursor-pointer"
            disabled={selectedCount() === 0}
            onClick={() => {
              const selected = Object.values(selectedContactsMap()).filter(
                (c) => !isAlreadyAdded(c)
              );
              const recipientsPayload = selected.map((c) => ({
                jid:
                  c.jid ||
                  (c.phone_number ? `${c.phone_number.replace(/\D/g, '')}@s.whatsapp.net` : ''),
                phone_number: c.phone_number || c.jid.split('@')[0],
                display_name: c.full_name || c.push_name || undefined
              }));
              setSelectedContactsMap({});
              setContactSearchFilter('');
              setSelectedAccountFilter('all');
              setAccountDropdownOpen(false);
              addRecipients(props.campaignId, recipientsPayload);
            }}
          >
            Add {selectedCount()} contact{selectedCount() === 1 ? '' : 's'}
          </button>
        </div>
      </div>
    </div>
  );
}
