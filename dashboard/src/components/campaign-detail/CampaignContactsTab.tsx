import { createSignal, createMemo, Show, For, type Component } from 'solid-js';
import { Checkbox } from '@kobalte/core/checkbox';
import { deleteRecipients, setActiveModal } from '../store';
import type { Recipient } from '../types';
import {
  Search,
  Plus,
  Trash2,
  Check,
  X,
  RotateCw,
  FileUp,
  Clock,
  CheckCheck,
  AlertCircle,
  Send
} from '../../icons';
import { MaskedPhone } from '../MaskedPhone';
import Segmented from '../Segmented';

/** Per-recipient delivery state as a compact chip; unknown states fall back to the raw name. */
const STATUS_STYLE: Record<
  string,
  { label: string; class: string; icon: Component<{ size?: number; class?: string }> }
> = {
  queued: { label: 'Queued', class: 'text-[#8696a0] bg-[#202c33] border-[#2a3942]', icon: Clock },
  typing: {
    label: 'Sending',
    class: 'text-[#53bdeb] bg-[#53bdeb]/10 border-[#53bdeb]/30',
    icon: Send
  },
  sent: {
    label: 'Sent',
    class: 'text-[#00a884] bg-[#00a884]/10 border-[#00a884]/30',
    icon: CheckCheck
  },
  failed: {
    label: 'Failed',
    class: 'text-[#f15c6d] bg-[#f15c6d]/10 border-[#f15c6d]/30',
    icon: AlertCircle
  },
  aborted: { label: 'Aborted', class: 'text-[#8696a0] bg-[#202c33] border-[#2a3942]', icon: X }
};

function StatusChip(props: { status: string }) {
  const style = () =>
    STATUS_STYLE[props.status.toLowerCase()] ?? {
      label: props.status,
      class: 'text-[#8696a0] bg-[#202c33] border-[#2a3942]',
      icon: Clock
    };
  return (
    <span
      class={`inline-flex items-center gap-1 h-5 px-1.5 rounded-md border text-[10.5px] font-medium whitespace-nowrap ${style().class}`}
    >
      {style().icon({ size: 11 })}
      {style().label}
    </span>
  );
}

/** Numbers, money and percentages: right-aligned so digits line up. */
const NUMERIC = /^[-+]?[\d.,]*\d%?$/;

export default function CampaignContactsTab(props: {
  campaignId: number;
  recipients: Recipient[];
}) {
  const [searchQuery, setSearchQuery] = createSignal('');
  const [recipientStatusFilter, setRecipientStatusFilter] = createSignal<string>('all');
  const [selectedRecipientIds, setSelectedRecipientIds] = createSignal<number[]>([]);

  /** Each recipient's template variables, parsed once per recipients change. */
  const customFields = createMemo(() => {
    const byId = new Map<number, Record<string, string>>();
    for (const r of props.recipients) {
      if (!r.custom_fields_json) continue;
      try {
        const parsed: unknown = JSON.parse(r.custom_fields_json);
        if (parsed && typeof parsed === 'object' && !Array.isArray(parsed)) {
          const fields: Record<string, string> = {};
          for (const [k, v] of Object.entries(parsed)) {
            if (v !== null && v !== undefined) fields[k] = String(v);
          }
          byId.set(r.id, fields);
        }
      } catch {}
    }
    return byId;
  });

  /** Every variable used by any recipient, in first-seen order: one table column each. */
  const customColumns = createMemo(() => {
    const keys = new Set<string>();
    for (const fields of customFields().values()) for (const k of Object.keys(fields)) keys.add(k);
    return [...keys];
  });

  /** "invoice_no" -> "Invoice no". */
  const columnLabel = (key: string) => {
    const words = key.replace(/_/g, ' ');
    return words.charAt(0).toUpperCase() + words.slice(1);
  };

  /** Variable columns whose every filled value is a number, amount or percentage. */
  const numericColumns = createMemo(() => {
    const numeric = new Set<string>();
    for (const key of customColumns()) {
      let any = false;
      let all = true;
      for (const fields of customFields().values()) {
        const v = fields[key]?.trim();
        if (!v) continue;
        any = true;
        if (!NUMERIC.test(v)) {
          all = false;
          break;
        }
      }
      if (any && all) numeric.add(key);
    }
    return numeric;
  });

  const statusCount = (key: string) =>
    key === 'all'
      ? props.recipients.length
      : props.recipients.filter((r) => r.status.toLowerCase() === key).length;
  const statusOptions = () =>
    (['all', 'queued', 'sent', 'failed'] as const).map((key) => ({
      value: key as string,
      label: (
        <span class="inline-flex items-center gap-1.5">
          <span>{key === 'all' ? 'All' : STATUS_STYLE[key].label}</span>
          <span class="tabular-nums text-[10px] opacity-70">{statusCount(key)}</span>
        </span>
      ),
      disabled: key !== 'all' && statusCount(key) === 0 && recipientStatusFilter() !== key
    }));

  const rowJid = (r: Recipient) =>
    r.jid && r.jid.includes('@') ? r.jid : `${r.phone_number.replace(/\D/g, '')}@s.whatsapp.net`;

  const filteredRecipients = createMemo(() => {
    let recs = props.recipients;
    const st = recipientStatusFilter().toLowerCase();
    if (st !== 'all') {
      recs = recs.filter((r) => r.status.toLowerCase() === st);
    }
    const q = searchQuery().toLowerCase().trim();
    if (q) {
      const fields = customFields();
      recs = recs.filter(
        (r) =>
          (r.display_name && r.display_name.toLowerCase().includes(q)) ||
          r.phone_number.includes(q) ||
          r.jid.includes(q) ||
          Object.values(fields.get(r.id) ?? {}).some((v) => v.toLowerCase().includes(q))
      );
    }
    return recs;
  });

  /** Selected rows among those shown, for the header checkbox's checked / mixed state. */
  const selectedShown = createMemo(() => {
    const ids = new Set(selectedRecipientIds());
    return filteredRecipients().filter((r) => ids.has(r.id)).length;
  });
  const allShownSelected = () =>
    filteredRecipients().length > 0 && selectedShown() === filteredRecipients().length;

  const toggleSelectAll = (checked: boolean) => {
    if (checked) {
      setSelectedRecipientIds(filteredRecipients().map((r) => r.id));
    } else {
      setSelectedRecipientIds([]);
    }
  };

  const toggleSelectRecipient = (id: number, checked: boolean) => {
    if (checked) {
      setSelectedRecipientIds((prev) => [...prev, id]);
    } else {
      setSelectedRecipientIds((prev) => prev.filter((item) => item !== id));
    }
  };

  const handleDeleteSelectedRecipients = () => {
    const ids = selectedRecipientIds();
    if (ids.length === 0) return;
    setActiveModal({
      type: 'confirm',
      title: 'Remove Target Contacts',
      message: `Are you sure you want to remove ${ids.length} selected contact(s) from this campaign?`,
      onConfirm: async () => {
        await deleteRecipients(props.campaignId, ids);
        setSelectedRecipientIds([]);
      }
    });
  };

  return (
    <div class="card rounded-2xl p-0 overflow-hidden">
      {/* Toolbar: filters and actions, or the selection and its action while rows are selected.
          Side padding matches the table cells so both line up. */}
      <div
        class={`py-3 px-4 max-sm:px-2 border-b border-border flex items-center gap-3 flex-wrap min-h-14 transition-colors ${
          selectedRecipientIds().length > 0 ? 'bg-[#00a884]/[0.06]' : ''
        }`}
      >
        <Show
          when={selectedRecipientIds().length > 0}
          fallback={
            <>
              <div class="search-input-wrap basis-full sm:basis-auto min-w-0">
                <Search size={14} class="search-icon" />
                <input
                  type="search"
                  aria-label="Search target contacts"
                  placeholder="Search name, number or variable"
                  class="search-input w-full! sm:w-64!"
                  value={searchQuery()}
                  onInput={(e) => setSearchQuery(e.currentTarget.value)}
                />
              </div>
              <Segmented
                label="Filter by delivery status"
                size="sm"
                class="max-sm:w-full max-sm:justify-between"
                options={statusOptions()}
                value={recipientStatusFilter()}
                onChange={setRecipientStatusFilter}
              />
              {/* Phones: the actions come first, as a full-width pair. */}
              <div class="flex items-center gap-2 ml-auto max-sm:order-first max-sm:w-full">
                <button
                  type="button"
                  class="btn-secondary h-8! px-3! text-xs! font-medium rounded-lg flex items-center justify-center gap-1.5 cursor-pointer max-sm:flex-1 max-sm:h-10!"
                  onClick={() =>
                    setActiveModal({ type: 'import_recipients', campaignId: props.campaignId })
                  }
                  title="Import target contacts with template variable columns"
                >
                  <FileUp size={13} />
                  <span>Import CSV / Excel</span>
                </button>
                <button
                  type="button"
                  class="btn-accent h-8! px-3! text-xs! font-medium rounded-lg flex items-center justify-center gap-1.5 cursor-pointer max-sm:flex-1 max-sm:h-10!"
                  onClick={() =>
                    setActiveModal({ type: 'add_contacts', campaignId: props.campaignId })
                  }
                >
                  <Plus size={13} />
                  <span>Add contacts</span>
                </button>
              </div>
            </>
          }
        >
          <div class="flex items-center gap-1.5">
            <button
              type="button"
              aria-label="Clear selection"
              title="Clear selection"
              class="w-8 h-8 p-0! -ml-2! rounded-lg! flex items-center justify-center text-text-muted hover:text-text-main bg-transparent! hover:bg-[#2a3942]! border-none! cursor-pointer outline-none focus-visible:ring-2 focus-visible:ring-accent/70"
              onClick={() => setSelectedRecipientIds([])}
            >
              <X size={15} />
            </button>
            <span class="text-sm font-semibold text-text-main tabular-nums" aria-live="polite">
              {selectedRecipientIds().length} selected
            </span>
          </div>
          <button
            type="button"
            class="btn-danger h-8! px-3! text-xs! font-medium rounded-lg flex items-center gap-1.5 cursor-pointer ml-auto"
            onClick={handleDeleteSelectedRecipients}
          >
            <Trash2 size={13} />
            <span>Remove from campaign</span>
          </button>
        </Show>
      </div>

      <div class="table-responsive">
        <table class="data-table">
          <thead>
            <tr>
              <th style={{ width: '40px', 'text-align': 'center' }}>
                <Checkbox
                  checked={allShownSelected()}
                  indeterminate={selectedShown() > 0 && !allShownSelected()}
                  onChange={(checked) => toggleSelectAll(checked)}
                >
                  <Checkbox.Input class="sr-only" aria-label="Select all shown contacts" />
                  <Checkbox.Control class="w-4 h-4 rounded border border-border-light bg-card flex items-center justify-center cursor-pointer">
                    <Checkbox.Indicator>
                      <Show
                        when={allShownSelected()}
                        fallback={<span class="w-2 h-0.5 rounded-full bg-accent" />}
                      >
                        <Check size={11} class="text-accent" />
                      </Show>
                    </Checkbox.Indicator>
                  </Checkbox.Control>
                </Checkbox>
              </th>
              <th class="max-sm:hidden" style={{ width: '44px' }}>
                #
              </th>
              <th>Contact</th>
              <th class="hidden md:table-cell">Phone number</th>
              <th class="hidden 2xl:table-cell">WhatsApp JID</th>
              <th>Status</th>
              <For each={customColumns()}>
                {(key) => (
                  <th
                    title={`Template variable {${key}}`}
                    style={numericColumns().has(key) ? { 'text-align': 'right' } : undefined}
                  >
                    <span class="block">{columnLabel(key)}</span>
                    <span class="block font-mono text-[10px] font-normal normal-case tracking-normal text-text-muted/70">
                      {`{${key}}`}
                    </span>
                  </th>
                )}
              </For>
            </tr>
          </thead>
          <tbody>
            <Show
              when={filteredRecipients().length > 0}
              fallback={
                <tr>
                  <td
                    colspan={6 + customColumns().length}
                    class="text-center py-12 text-text-muted text-xs"
                  >
                    <Show
                      when={searchQuery() || recipientStatusFilter() !== 'all'}
                      fallback="No target contacts yet. Add contacts or import a CSV / Excel file."
                    >
                      <div class="flex flex-col items-center justify-center gap-2.5">
                        <span>No contacts match your search or filter.</span>
                        <button
                          type="button"
                          class="btn-accent h-7! px-3! text-[11px]! font-semibold rounded-md flex items-center gap-1.5 cursor-pointer"
                          onClick={() => {
                            setSearchQuery('');
                            setRecipientStatusFilter('all');
                          }}
                        >
                          <RotateCw size={11} stroke-width={2.5} />
                          <span>Reset filters</span>
                        </button>
                      </div>
                    </Show>
                  </td>
                </tr>
              }
            >
              <For each={filteredRecipients()}>
                {(r, idx) => {
                  const isChecked = () => selectedRecipientIds().includes(r.id);
                  return (
                    <tr class={isChecked() ? 'bg-[#00a884]/[0.05]' : ''}>
                      <td style={{ 'text-align': 'center' }}>
                        <Checkbox
                          checked={isChecked()}
                          onChange={(ch) => toggleSelectRecipient(r.id, ch)}
                        >
                          <Checkbox.Input
                            class="sr-only"
                            aria-label={`Select ${r.display_name || 'this contact'}`}
                          />
                          <Checkbox.Control class="w-4 h-4 rounded border border-[#2a3942] bg-[#182229] flex items-center justify-center cursor-pointer">
                            <Checkbox.Indicator>
                              <Check size={11} class="text-[#00a884]" />
                            </Checkbox.Indicator>
                          </Checkbox.Control>
                        </Checkbox>
                      </td>
                      <td class="max-sm:hidden">
                        <span class="text-xs text-[#8696a0] tabular-nums">{idx() + 1}</span>
                      </td>
                      <td>
                        <div class="flex items-center gap-2.5">
                          <div class="relative w-8 h-8 shrink-0">
                            <img
                              src={`/api/contacts/${encodeURIComponent(rowJid(r))}/avatar-image`}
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
                              {(r.display_name || r.phone_number || 'U').charAt(0).toUpperCase()}
                            </div>
                          </div>
                          <div class="min-w-0">
                            <strong class="text-xs text-[#e9edef] whitespace-nowrap block">
                              {r.display_name || <MaskedPhone value={r.phone_number} />}
                            </strong>
                            {/* The phone column is hidden on small screens; the number moves here. */}
                            <span class="md:hidden block text-[11px] font-mono text-accent">
                              <MaskedPhone value={r.phone_number} />
                            </span>
                          </div>
                        </div>
                      </td>
                      <td class="hidden md:table-cell">
                        <span class="text-xs font-mono text-[#00a884]">
                          <MaskedPhone value={r.phone_number} />
                        </span>
                      </td>
                      <td class="hidden 2xl:table-cell">
                        <span class="text-xs font-mono text-[#8696a0]">
                          <MaskedPhone value={rowJid(r)} />
                        </span>
                      </td>
                      <td>
                        <StatusChip status={r.status} />
                      </td>
                      <For each={customColumns()}>
                        {(key) => {
                          const value = () => customFields().get(r.id)?.[key];
                          const numeric = () => numericColumns().has(key);
                          return (
                            <td style={numeric() ? { 'text-align': 'right' } : undefined}>
                              <Show
                                when={value()}
                                fallback={<span class="text-xs text-text-muted">-</span>}
                              >
                                {(v) => (
                                  <span
                                    class={`text-xs text-[#d1d7db] whitespace-nowrap ${
                                      numeric() ? 'tabular-nums' : ''
                                    }`}
                                  >
                                    {v()}
                                  </span>
                                )}
                              </Show>
                            </td>
                          );
                        }}
                      </For>
                    </tr>
                  );
                }}
              </For>
            </Show>
          </tbody>
        </table>
      </div>
    </div>
  );
}
