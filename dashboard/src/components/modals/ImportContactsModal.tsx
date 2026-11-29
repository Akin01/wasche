import { createSignal, createMemo, onSettled, Show, For } from 'solid-js';
import { accounts, contactGroups, fetchContactGroups, importContacts } from '../store';
import type { ContactImportResult } from '../store';
import { parsePastedNumbers } from '../import/spreadsheet';
import {
  ColumnSelect,
  CountryCodeInput,
  FIELD_LABEL_CLASS,
  FilePickerField,
  HeaderRowToggle,
  InvalidRowsPanel,
  PreviewTable,
  SELECT_CLASS,
  TEXT_INPUT_CLASS,
  createSpreadsheetSource
} from '../import/ImportFields';
import { CheckCircle2, FileText, Users } from '../../icons';

type SourceMode = 'file' | 'paste';
type GroupMode = 'none' | 'existing' | 'new';

interface PendingContact {
  phone_number: string;
  name?: string;
  label: string;
}

function segmentStyle(active: boolean) {
  return {
    background: active ? 'rgba(0,168,132,0.15)' : 'transparent',
    border: active ? '1px solid rgba(0,168,132,0.45)' : '1px solid #2a3942',
    color: active ? '#00a884' : '#8696a0'
  };
}

export default function ImportContactsModal(props: { onClose: () => void }) {
  const source = createSpreadsheetSource();
  const [mode, setMode] = createSignal<SourceMode>('file');
  const [pasteText, setPasteText] = createSignal('');
  const [countryCode, setCountryCode] = createSignal('');
  const [accountId, setAccountId] = createSignal('');
  const [groupMode, setGroupMode] = createSignal<GroupMode>('none');
  const [existingGroupId, setExistingGroupId] = createSignal<number>(-1);
  const [newGroupName, setNewGroupName] = createSignal('');
  const [submitting, setSubmitting] = createSignal(false);
  const [result, setResult] = createSignal<ContactImportResult | null>(null);
  const [submittedLabels, setSubmittedLabels] = createSignal<string[]>([]);

  onSettled(() => {
    fetchContactGroups();
  });

  const pending = createMemo<PendingContact[]>(() => {
    if (mode() === 'paste') {
      return parsePastedNumbers(pasteText()).map((entry, i) => ({
        phone_number: entry.phone,
        name: entry.name || undefined,
        label: `Entry ${i + 1}`
      }));
    }
    const phoneCol = source.phoneColumn();
    if (phoneCol < 0) return [];
    const nameCol = source.nameColumn();
    const table = source.table();
    const out: PendingContact[] = [];
    table.rows.forEach((row, i) => {
      const phone = (row[phoneCol] || '').trim();
      if (!phone) return;
      const name = nameCol >= 0 ? (row[nameCol] || '').trim() : '';
      out.push({
        phone_number: phone,
        name: name || undefined,
        label: `Line ${table.lineNumbers[i]}`
      });
    });
    return out;
  });

  const groupReady = () =>
    groupMode() === 'none' ||
    (groupMode() === 'existing' && existingGroupId() >= 0) ||
    (groupMode() === 'new' && newGroupName().trim() !== '');

  const canSubmit = () => !submitting() && pending().length > 0 && groupReady();

  const handleSubmit = async () => {
    if (!canSubmit()) return;
    const list = pending();
    setSubmitting(true);
    const res = await importContacts({
      contacts: list.map(({ phone_number, name }) => ({ phone_number, name })),
      default_country_code: countryCode() || undefined,
      account_id: accountId() || undefined,
      group_id: groupMode() === 'existing' ? existingGroupId() : undefined,
      new_group_name: groupMode() === 'new' ? newGroupName().trim() : undefined
    });
    setSubmitting(false);
    if (res) {
      setSubmittedLabels(list.map((c) => c.label));
      setResult(res);
    }
  };

  const startOver = () => {
    source.reset();
    setPasteText('');
    setNewGroupName('');
    setGroupMode('none');
    setResult(null);
    setSubmittedLabels([]);
  };

  return (
    <Show
      when={result()}
      fallback={
        <div class="space-y-4">
          {/* Source selector */}
          <div class="flex items-center gap-1.5">
            <button
              type="button"
              style={segmentStyle(mode() === 'file')}
              class="h-7 px-3 rounded-lg text-xs font-medium cursor-pointer flex items-center gap-1.5"
              onClick={() => setMode('file')}
            >
              <FileText size={12} />
              <span>Upload File</span>
            </button>
            <button
              type="button"
              style={segmentStyle(mode() === 'paste')}
              class="h-7 px-3 rounded-lg text-xs font-medium cursor-pointer flex items-center gap-1.5"
              onClick={() => setMode('paste')}
            >
              <span>Paste Numbers</span>
            </button>
          </div>

          <Show
            when={mode() === 'file'}
            fallback={
              <div>
                <label class={FIELD_LABEL_CLASS}>Phone Numbers</label>
                <textarea
                  class="w-full h-36 bg-[#111b21] border border-[#2a3942] rounded-xl p-3 text-xs font-mono text-[#e9edef] placeholder-[#8696a0] focus:outline-none focus:border-[#00a884] resize-y"
                  placeholder={'+1 415 555 2671\n628123456789, Budi\n0812-3456-7890'}
                  value={pasteText()}
                  onInput={(e) => setPasteText(e.currentTarget.value)}
                />
                <p class="text-[10.5px] text-[#8696a0] mt-1">
                  One number per line. Add a name after a comma, semicolon or tab.{' '}
                  {pending().length} number(s) detected.
                </p>
              </div>
            }
          >
            <FilePickerField source={source} />
            <Show when={source.table().headers.length > 0}>
              <HeaderRowToggle source={source} />
              <div class="grid grid-cols-2 gap-3">
                <ColumnSelect
                  label="Phone Number"
                  headers={source.table().headers}
                  value={source.phoneColumn()}
                  onChange={source.setPhoneColumn}
                />
                <ColumnSelect
                  label="Name"
                  optional
                  headers={source.table().headers}
                  value={source.nameColumn()}
                  onChange={source.setNameColumn}
                />
              </div>
              <PreviewTable
                headers={source.table().headers}
                rows={source.table().rows.slice(0, 5)}
                total={source.table().rows.length}
              />
            </Show>
          </Show>

          <div class="grid grid-cols-2 gap-3">
            <CountryCodeInput value={countryCode()} onInput={setCountryCode} />
            <div>
              <label class={FIELD_LABEL_CLASS}>Link to Account</label>
              <select class={SELECT_CLASS} onChange={(e) => setAccountId(e.currentTarget.value)}>
                <option value="" selected={accountId() === ''}>
                  None (contacts archive only)
                </option>
                <For each={accounts()}>
                  {(a) => (
                    <option value={a.account_id} selected={accountId() === a.account_id}>
                      {a.account_id}
                    </option>
                  )}
                </For>
              </select>
            </div>
          </div>

          {/* Group assignment */}
          <div class="space-y-2">
            <span class={FIELD_LABEL_CLASS}>Group Assignment</span>
            <div class="flex items-center gap-1.5 flex-wrap">
              <For
                each={[
                  { key: 'none' as const, label: 'None' },
                  { key: 'existing' as const, label: 'Add to Existing Group' },
                  { key: 'new' as const, label: 'Create New Group' }
                ]}
              >
                {(opt) => (
                  <button
                    type="button"
                    style={segmentStyle(groupMode() === opt.key)}
                    class="h-7 px-3 rounded-lg text-xs font-medium cursor-pointer"
                    onClick={() => setGroupMode(opt.key)}
                  >
                    {opt.label}
                  </button>
                )}
              </For>
            </div>
            <Show when={groupMode() === 'existing'}>
              <Show
                when={contactGroups().length > 0}
                fallback={
                  <p class="text-[11px] text-[#8696a0]">
                    No groups yet. Choose "Create New Group" instead.
                  </p>
                }
              >
                <select
                  class={SELECT_CLASS}
                  onChange={(e) => setExistingGroupId(Number(e.currentTarget.value))}
                >
                  <option value="-1" selected={existingGroupId() === -1}>
                    — Select group —
                  </option>
                  <For each={contactGroups()}>
                    {(g) => (
                      <option value={String(g.id)} selected={existingGroupId() === g.id}>
                        {g.name} ({g.member_count})
                      </option>
                    )}
                  </For>
                </select>
              </Show>
            </Show>
            <Show when={groupMode() === 'new'}>
              <input
                type="text"
                class={TEXT_INPUT_CLASS}
                placeholder='e.g. "Webinar Attendees 2026"'
                value={newGroupName()}
                onInput={(e) => setNewGroupName(e.currentTarget.value)}
              />
            </Show>
          </div>

          <div class="flex items-center justify-between pt-3 border-t border-[#222d34]">
            <span class="text-xs text-[#8696a0]">
              <Show
                when={mode() === 'paste' || source.phoneColumn() >= 0 || !source.fileName()}
                fallback={<span class="text-[#f15c6d]">Select the phone number column</span>}
              >
                {pending().length} contact(s) ready
              </Show>
            </span>
            <div class="flex items-center gap-2.5">
              <button
                class="btn-cancel h-8 px-3.5 text-xs font-medium rounded-lg cursor-pointer"
                onClick={props.onClose}
              >
                Cancel
              </button>
              <button
                class="btn-accent h-8 px-3.5 text-xs font-medium rounded-lg cursor-pointer"
                disabled={!canSubmit()}
                onClick={handleSubmit}
              >
                {submitting() ? 'Importing...' : `Import ${pending().length} Contacts`}
              </button>
            </div>
          </div>
        </div>
      }
    >
      {(res) => (
        <div class="space-y-4">
          <div class="flex items-start gap-3 p-3 rounded-xl border border-[#00a884]/40 bg-[#00a884]/10">
            <CheckCircle2 size={18} class="text-[#00a884] shrink-0 mt-0.5" />
            <div class="min-w-0 text-xs">
              <strong class="block text-[#e9edef]">
                Imported {res().imported} of {submittedLabels().length} contact(s)
              </strong>
              <Show when={res().group}>
                {(group) => (
                  <span class="flex items-center gap-1 text-[#8696a0] mt-0.5">
                    <Users size={11} />
                    Added to group "{group().name}" ({group().member_count} members)
                  </span>
                )}
              </Show>
            </div>
          </div>
          <InvalidRowsPanel
            invalid={res().invalid}
            describeRow={(row) => submittedLabels()[row] ?? `Row ${row + 1}`}
          />
          <div class="flex items-center justify-end gap-2.5 pt-3 border-t border-[#222d34]">
            <button
              class="btn-cancel h-8 px-3.5 text-xs font-medium rounded-lg cursor-pointer"
              onClick={startOver}
            >
              Import More
            </button>
            <button
              class="btn-accent h-8 px-3.5 text-xs font-medium rounded-lg cursor-pointer"
              onClick={props.onClose}
            >
              Done
            </button>
          </div>
        </div>
      )}
    </Show>
  );
}
