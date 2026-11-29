import { createSignal, onSettled, Show, For } from 'solid-js';
import { Checkbox } from '@kobalte/core/checkbox';
import {
  contacts,
  contactsTotal,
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
  accounts,
  fetchContacts,
  syncContacts,
  setActiveModal,
  updateContactName
} from './store';
import { getAccountStatusState } from './types';
import type { Contact, GroupTag } from './types';
import { groupChipStyle, groupColor } from './groups';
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
  Layers,
  Plus,
  Trash2
} from 'lucide-solid';

const contactKey = (c: Contact) => c.jid || c.id || '';

export default function ContactsView() {
  let searchTimer: any;
  const handleSearch = (e: InputEvent & { currentTarget: HTMLInputElement }) => {
    const q = e.currentTarget.value;
    setContactsSearchQuery(q);
    clearTimeout(searchTimer);
    searchTimer = setTimeout(() => {
      fetchContacts(q, selectedAccountForContacts(), false, selectedGroupForContacts());
    }, 250);
  };
  const [editingJid, setEditingJid] = createSignal<string | null>(null);
  const [editingName, setEditingName] = createSignal('');

  const handleStartEdit = (jid: string, currentName: string) => {
    setEditingJid(jid);
    setEditingName(currentName);
  };

  const handleSaveEdit = async (jid: string) => {
    const newName = editingName().trim();
    if (!newName) {
      setEditingJid(null);
      return;
    }
    const ok = await updateContactName(jid, newName);
    if (ok) {
      setEditingJid(null);
    }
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
    document.addEventListener('mousedown', handleOutsideClick);
    return () => {
      document.removeEventListener('mousedown', handleOutsideClick);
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
    setSelectedAccountForContacts(acc);
    setSelectedIds([]);
    fetchContacts(contactsSearchQuery(), acc, false, selectedGroupForContacts());
  };

  const handleGroupFilter = (groupId: number | null) => {
    setSelectedGroupForContacts(groupId);
    setSelectedIds([]);
    fetchContacts(contactsSearchQuery(), selectedAccountForContacts(), false, groupId);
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

  const handleBulkAssign = async (groupId: number) => {
    setBulkMenu(null);
    if (await addContactsToGroup(groupId, selectedIds())) setSelectedIds([]);
  };

  const handleBulkRemove = async (groupId: number) => {
    setBulkMenu(null);
    if (await removeContactsFromGroup(groupId, selectedIds())) setSelectedIds([]);
  };

  return (
    <div class="space-y-6">
      {/* Header and Controls Card */}
      <div class="card p-4 px-5 flex items-center justify-between flex-wrap gap-4">
        <div class="flex items-center gap-3">
          <div class="w-10 h-10 rounded-xl bg-[#202c33] border border-border-light flex items-center justify-center text-accent">
            <Users size={20} />
          </div>
          <div>
            <h2 class="text-sm font-bold text-text-main tracking-wide">
              WhatsApp Contacts Archive
            </h2>
            <p class="text-xs text-text-muted">
              Synced address book contacts and JID mappings across your linked WhatsApp accounts.
            </p>
          </div>
        </div>

        <div class="flex items-center gap-2.5 flex-wrap">
          {/* Search Input */}
          <div class="search-input-wrap">
            <Search size={14} class="search-icon" />
            <input
              type="text"
              placeholder="Search contacts..."
              class="search-input"
              value={contactsSearchQuery()}
              onInput={handleSearch}
            />
          </div>

          {/* Account Filter */}
          {/* Account Filter Custom Dropdown */}
          <div class="relative shrink-0" ref={dropdownWrapRef}>
            <button
              type="button"
              style={{ border: '1px solid #2a3942', background: '#182229' }}
              class="h-8 px-3 rounded-lg text-xs text-text-main flex items-center justify-between gap-2.5 cursor-pointer hover:border-accent transition-colors focus:outline-none focus:border-accent min-w-38.75"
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
              <div class="absolute right-0 top-full mt-1.5 bg-card border border-border-light rounded-xl shadow-dropdown p-1.5 z-50 min-w-57.5 max-h-60 overflow-y-auto space-y-1 animate-popover">
                <For each={accountOptions()}>
                  {(opt) => {
                    const isSelected = () => opt.value === selectedAccountForContacts();
                    const isAll = opt.value === 'all';
                    return (
                      <div
                        class={`px-2.5 py-2 text-xs rounded-lg cursor-pointer flex items-center justify-between transition-colors ${
                          isSelected()
                            ? 'bg-[#202c33] text-accent'
                            : 'text-text-main hover:bg-[#202c33]'
                        }`}
                        onClick={() => {
                          handleAccountChange(opt.value);
                          setAccountDropdownOpen(false);
                        }}
                      >
                        <div class="flex items-center gap-2.5 min-w-0">
                          {isAll ? (
                            <div class="w-6 h-6 rounded-full bg-[#202c33] border border-border-light flex items-center justify-center text-accent shrink-0">
                              <Users size={12} />
                            </div>
                          ) : (
                            <div class="w-6 h-6 rounded-full bg-[#202c33] border border-border-light flex items-center justify-center text-[10.5px] font-bold text-accent shrink-0">
                              {opt.label.charAt(0).toUpperCase()}
                            </div>
                          )}
                          <div class="min-w-0">
                            <strong class="font-medium text-text-main block truncate">
                              {opt.label}
                            </strong>
                            <span class="block text-[10px] text-text-muted font-mono truncate">
                              {opt.phone || (isAll ? 'All synced contacts' : 'WhatsApp Account')}
                            </span>
                          </div>
                        </div>
                        <div class="flex items-center gap-2 shrink-0">
                          {!isAll && (
                            <span
                              class={`w-1.5 h-1.5 rounded-full ${
                                opt.isOnline ? 'bg-accent' : 'bg-danger'
                              }`}
                            />
                          )}
                          {isSelected() && <Check size={13} class="text-accent" />}
                        </div>
                      </div>
                    );
                  }}
                </For>
              </div>
            </Show>
          </div>
          {/* Sync Button */}
          <button
            class="btn-secondary h-8 px-3 text-xs font-medium rounded-lg flex items-center gap-1.5 cursor-pointer"
            onClick={() => syncContacts()}
            title="Sync WhatsApp contacts archive"
          >
            <RefreshCw size={13} />
            <span>Sync</span>
          </button>
          {/* Import Button */}
          <button
            class="btn-accent h-8 px-3 text-xs font-medium rounded-lg flex items-center gap-1.5 cursor-pointer"
            onClick={() => setActiveModal({ type: 'import_contacts' })}
            title="Import contacts from CSV / Excel or pasted numbers"
          >
            <FileUp size={13} />
            <span>Import Contacts</span>
          </button>
        </div>
      </div>

      {/* Group Filter Pills */}
      <div class="card p-3 px-5 flex items-center gap-3">
        <div class="flex flex-wrap items-center gap-1.5 flex-1 min-w-0">
          <span class="text-xs text-text-muted mr-1 flex items-center gap-1 shrink-0">
            <Layers size={12} />
            <span>Groups:</span>
          </span>
          <button
            type="button"
            style={{
              background:
                selectedGroupForContacts() === null ? 'rgba(0,168,132,0.15)' : 'transparent',
              border:
                selectedGroupForContacts() === null
                  ? '1px solid rgba(0,168,132,0.45)'
                  : '1px solid #2a3942',
              color: selectedGroupForContacts() === null ? '#00a884' : '#8696a0'
            }}
            class="h-7 px-2.5 rounded-lg text-xs font-medium cursor-pointer transition-all hover:text-text-main shrink-0"
            onClick={() => handleGroupFilter(null)}
          >
            All Contacts
          </button>
          <For each={contactGroups()}>
            {(g) => {
              const isSelected = () => selectedGroupForContacts() === g.id;
              return (
                <button
                  type="button"
                  style={
                    isSelected()
                      ? groupChipStyle(g.id)
                      : { background: 'transparent', border: '1px solid #2a3942', color: '#8696a0' }
                  }
                  class="h-7 px-2.5 rounded-lg text-xs font-medium cursor-pointer transition-all hover:text-text-main flex items-center gap-1.5 shrink-0"
                  onClick={() => handleGroupFilter(g.id)}
                >
                  <span
                    class="w-2 h-2 rounded-full shrink-0"
                    style={{ background: groupColor(g.id) }}
                  />
                  <span>{g.name}</span>
                  <span class="text-[10px] font-mono opacity-80">({g.member_count})</span>
                </button>
              );
            }}
          </For>
        </div>
        <button
          class="btn-secondary h-8 px-3 text-xs font-medium rounded-lg flex items-center gap-1.5 cursor-pointer shrink-0"
          onClick={() => setActiveModal({ type: 'manage_groups' })}
        >
          <Layers size={13} />
          <span>Manage Groups</span>
        </button>
      </div>

      {/* Contacts Table */}
      <div class="card p-0 overflow-hidden">
        <div class="p-3 px-5 border-b border-border flex items-center justify-between gap-3 flex-wrap text-xs text-text-muted min-h-14">
          <Show
            when={selectedIds().length > 0}
            fallback={
              <span>
                Showing {contacts().length} of {contactsTotal()} contacts
              </span>
            }
          >
            <div class="flex items-center gap-2 flex-wrap" ref={bulkMenuRef}>
              <span class="font-medium text-text-main">{selectedIds().length} selected</span>
              <div class="relative">
                <button
                  class="btn-accent h-7 px-2.5 text-xs font-medium rounded-lg flex items-center gap-1.5 cursor-pointer"
                  onClick={() => setBulkMenu(bulkMenu() === 'assign' ? null : 'assign')}
                >
                  <Plus size={12} />
                  <span>Assign to Group</span>
                  <ChevronDown size={12} />
                </button>
                <Show when={bulkMenu() === 'assign'}>
                  <div class="absolute left-0 top-full mt-1.5 bg-card border border-border-light rounded-xl shadow-dropdown p-1.5 z-50 min-w-52 max-h-60 overflow-y-auto space-y-0.5 animate-popover">
                    <Show
                      when={contactGroups().length > 0}
                      fallback={
                        <div
                          class="px-2.5 py-2 text-xs rounded-lg cursor-pointer text-accent hover:bg-[#202c33]"
                          onClick={() => {
                            setBulkMenu(null);
                            setActiveModal({ type: 'manage_groups' });
                          }}
                        >
                          No groups yet. Create one…
                        </div>
                      }
                    >
                      <For each={contactGroups()}>
                        {(g) => (
                          <div
                            class="px-2.5 py-2 text-xs rounded-lg cursor-pointer flex items-center gap-2 text-text-main hover:bg-[#202c33]"
                            onClick={() => handleBulkAssign(g.id)}
                          >
                            <span
                              class="w-2 h-2 rounded-full shrink-0"
                              style={{ background: groupColor(g.id) }}
                            />
                            <span class="truncate">{g.name}</span>
                          </div>
                        )}
                      </For>
                    </Show>
                  </div>
                </Show>
              </div>
              <Show when={removableGroups().length > 0}>
                <div class="relative">
                  <button
                    class="btn-secondary h-7 px-2.5 text-xs font-medium rounded-lg flex items-center gap-1.5 cursor-pointer"
                    onClick={() => setBulkMenu(bulkMenu() === 'remove' ? null : 'remove')}
                  >
                    <Trash2 size={12} />
                    <span>Remove from Group</span>
                    <ChevronDown size={12} />
                  </button>
                  <Show when={bulkMenu() === 'remove'}>
                    <div class="absolute left-0 top-full mt-1.5 bg-card border border-border-light rounded-xl shadow-dropdown p-1.5 z-50 min-w-52 max-h-60 overflow-y-auto space-y-0.5 animate-popover">
                      <For each={removableGroups()}>
                        {(g) => (
                          <div
                            class="px-2.5 py-2 text-xs rounded-lg cursor-pointer flex items-center gap-2 text-text-main hover:bg-[#202c33]"
                            onClick={() => handleBulkRemove(g.id)}
                          >
                            <span
                              class="w-2 h-2 rounded-full shrink-0"
                              style={{ background: groupColor(g.id) }}
                            />
                            <span class="truncate">{g.name}</span>
                          </div>
                        )}
                      </For>
                    </div>
                  </Show>
                </div>
              </Show>
              <button
                type="button"
                style={{ border: 'none', background: 'transparent' }}
                class="h-7 px-2 text-[11px] font-medium text-text-muted hover:text-danger cursor-pointer"
                onClick={() => setSelectedIds([])}
              >
                Clear selection
              </button>
            </div>
          </Show>
          <Show when={contactsLoading()}>
            <span class="text-accent flex items-center gap-1">
              <RefreshCw size={12} class="animate-spin" /> Loading contacts...
            </span>
          </Show>
        </div>

        <div
          class="table-responsive max-h-[calc(100vh-270px)] min-h-100 overflow-y-auto"
          onScroll={handleTableScroll}
        >
          <table class="data-table">
            <thead class="sticky top-0 bg-[#111b21] z-10 shadow-xs">
              <tr>
                <th style={{ width: '40px', 'text-align': 'center' }}>
                  <Checkbox
                    checked={isAllSelected()}
                    onChange={(checked) =>
                      setSelectedIds(checked ? contacts().map(contactKey) : [])
                    }
                  >
                    <Checkbox.Input class="sr-only" />
                    <Checkbox.Control class="w-4 h-4 rounded border border-border-light bg-card flex items-center justify-center cursor-pointer">
                      <Checkbox.Indicator>
                        <Check size={11} class="text-accent" />
                      </Checkbox.Indicator>
                    </Checkbox.Control>
                  </Checkbox>
                </th>
                <th style={{ width: '50px' }}>#</th>
                <th>Contact Name</th>
                <th>Phone Number</th>
                <th>WhatsApp JID</th>
                <th style={{ 'text-align': 'right' }}>Actions</th>
              </tr>
            </thead>
            <tbody>
              <Show
                when={contacts().length > 0}
                fallback={
                  <tr>
                    <td colspan="6" class="text-center py-12 text-text-muted">
                      {contactsLoading() ? 'Loading contacts...' : 'No contacts found.'}
                    </td>
                  </tr>
                }
              >
                <For each={contacts()}>
                  {(c, idx) => (
                    <tr class={selectedIds().includes(contactKey(c)) ? 'bg-[#202c33]/40' : ''}>
                      <td style={{ 'text-align': 'center' }}>
                        <Checkbox
                          checked={selectedIds().includes(contactKey(c))}
                          onChange={(checked) => toggleSelect(contactKey(c), checked)}
                        >
                          <Checkbox.Input class="sr-only" />
                          <Checkbox.Control class="w-4 h-4 rounded border border-border-light bg-card flex items-center justify-center cursor-pointer">
                            <Checkbox.Indicator>
                              <Check size={11} class="text-accent" />
                            </Checkbox.Indicator>
                          </Checkbox.Control>
                        </Checkbox>
                      </td>
                      <td>
                        <span class="text-xs text-text-muted font-mono">{idx() + 1}</span>
                      </td>
                      <td>
                        <div class="flex items-center gap-2.5">
                          <div class="relative w-8 h-8 shrink-0">
                            <img
                              src={
                                c.avatar_url ||
                                `/api/contacts/${encodeURIComponent(c.jid || c.id || '')}/avatar-image`
                              }
                              alt={c.full_name || 'Contact'}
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
                              class="w-8 h-8 rounded-full bg-[#202c33] border border-border-light items-center justify-center text-xs font-bold text-accent shrink-0"
                            >
                              {(c.full_name || c.first_name || c.push_name || c.phone_number || 'U')
                                .charAt(0)
                                .toUpperCase()}
                            </div>
                          </div>
                          <div class="flex-1 min-w-0">
                            <Show
                              when={editingJid() === (c.jid || c.id)}
                              fallback={
                                <div class="flex items-center gap-1.5 group">
                                  <strong class="text-xs text-text-main block truncate">
                                    {c.full_name ||
                                      c.first_name ||
                                      c.push_name ||
                                      c.business_name ||
                                      'Unknown Contact'}
                                  </strong>
                                  <button
                                    type="button"
                                    style={{
                                      border: 'none',
                                      background: 'transparent',
                                      padding: '0'
                                    }}
                                    class="text-text-muted hover:text-accent opacity-0 group-hover:opacity-100 transition-opacity cursor-pointer p-0.5 flex items-center shrink-0"
                                    title="Edit contact name"
                                    onClick={() =>
                                      handleStartEdit(
                                        c.jid || c.id || '',
                                        c.full_name || c.first_name || c.push_name || ''
                                      )
                                    }
                                  >
                                    <Pencil size={12} />
                                  </button>
                                </div>
                              }
                            >
                              <div class="flex items-center gap-1.5">
                                <input
                                  type="text"
                                  class="bg-[#111b21] border border-accent rounded-lg px-2 py-0.5 text-xs text-text-main focus:outline-none focus:ring-1 focus:ring-accent min-w-35"
                                  value={editingName()}
                                  onInput={(e) => setEditingName(e.currentTarget.value)}
                                  onKeyDown={(e) => {
                                    if (e.key === 'Enter') handleSaveEdit(c.jid || c.id || '');
                                    if (e.key === 'Escape') setEditingJid(null);
                                  }}
                                  autofocus
                                />
                                <button
                                  type="button"
                                  style={{ border: 'none', background: 'transparent' }}
                                  class="text-accent hover:text-[#06cf9c] cursor-pointer p-1"
                                  title="Save Name"
                                  onClick={() => handleSaveEdit(c.jid || c.id || '')}
                                >
                                  <Check size={13} />
                                </button>
                                <button
                                  type="button"
                                  style={{ border: 'none', background: 'transparent' }}
                                  class="text-text-muted hover:text-text-main cursor-pointer p-1"
                                  title="Cancel"
                                  onClick={() => setEditingJid(null)}
                                >
                                  <X size={13} />
                                </button>
                              </div>
                            </Show>
                            <Show when={c.business_name}>
                              <span class="text-[10px] text-text-muted block truncate">
                                {c.business_name}
                              </span>
                            </Show>
                            <Show when={(c.groups || []).length > 0}>
                              <div class="flex items-center gap-1 flex-wrap mt-1">
                                <For each={c.groups || []}>
                                  {(g) => (
                                    <span
                                      class="h-4.5 px-1.5 rounded-full text-[10px] font-medium flex items-center"
                                      style={groupChipStyle(g.id)}
                                    >
                                      {g.name}
                                    </span>
                                  )}
                                </For>
                              </div>
                            </Show>
                          </div>
                        </div>
                      </td>
                      <td>
                        <span class="text-xs font-mono text-accent">
                          {c.phone_number && !c.phone_number.includes('@')
                            ? c.phone_number.startsWith('+')
                              ? c.phone_number
                              : `+${c.phone_number}`
                            : 'No phone number'}
                        </span>
                      </td>
                      <td>
                        <span class="text-xs font-mono text-text-muted">{c.jid}</span>
                      </td>
                      <td style={{ 'text-align': 'right' }}>
                        <div class="flex items-center justify-end gap-1.5">
                          <button
                            class="token-chip-btn"
                            title="Edit Contact Name"
                            onClick={() =>
                              handleStartEdit(
                                c.jid || c.id || '',
                                c.full_name || c.first_name || c.push_name || ''
                              )
                            }
                          >
                            <Pencil size={13} />
                          </button>
                          <button
                            class="token-chip-btn"
                            title="Send Direct WhatsApp Message"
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
                        </div>
                      </td>
                    </tr>
                  )}
                </For>
              </Show>
            </tbody>
          </table>
        </div>

        {/* Infinite Scroll Status */}
        <Show when={contactsLoading() && contacts().length > 0}>
          <div class="p-3 text-center text-xs text-accent flex items-center justify-center gap-1.5 border-t border-border">
            <RefreshCw size={12} class="animate-spin" />
            <span>Loading more contacts...</span>
          </div>
        </Show>
        <Show when={!contactsHasMore() && contacts().length > 0}>
          <div class="p-3 text-center text-xs text-text-muted border-t border-border">
            All {contactsTotal()} contacts loaded
          </div>
        </Show>
      </div>
    </div>
  );
}
