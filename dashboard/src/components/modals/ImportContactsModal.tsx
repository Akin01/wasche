import { createSignal, createMemo, createUniqueId, onSettled, Show } from 'solid-js';
import {
  accounts,
  contactGroups,
  fetchContactGroups,
  importContacts,
  selectedGroupForContacts
} from '../store';
import type { ContactImportResult } from '../store';
import { parsePastedNumbers } from '../import/spreadsheet';
import {
  ColumnSelect,
  CountryCodeSelect,
  countLocalNumbers,
  FIELD_LABEL_CLASS,
  HINT_CLASS,
  FilePickerField,
  HeaderRowToggle,
  ImportSection,
  ImportSuccess,
  InvalidRowsPanel,
  OptionSelect,
  PreviewTable,
  TEXT_INPUT_CLASS,
  createSpreadsheetSource
} from '../import/ImportFields';
import { groupColor } from '../groups';
import { FileText, FileUp, Type, Users } from '../../icons';
import Segmented from '../Segmented';
import { phoneText } from '../MaskedPhone';

type SourceMode = 'file' | 'paste';
type GroupMode = 'none' | 'existing' | 'new';

interface PendingContact {
  phone_number: string;
  name?: string;
  label: string;
}

export default function ImportContactsModal(props: { onClose: () => void }) {
  const source = createSpreadsheetSource();
  const [mode, setMode] = createSignal<SourceMode>('file');
  const [pasteText, setPasteText] = createSignal('');
  const [countryCode, setCountryCode] = createSignal('');
  const [accountId, setAccountId] = createSignal('');
  // Opening the importer while a group is selected in the tree targets that group.
  const initialGroupId = selectedGroupForContacts();
  /** "none", "new", or an existing group id. */
  const [groupChoice, setGroupChoice] = createSignal(
    initialGroupId === null ? 'none' : String(initialGroupId)
  );
  const groupMode = (): GroupMode =>
    groupChoice() === 'none' ? 'none' : groupChoice() === 'new' ? 'new' : 'existing';
  const existingGroupId = () => (groupMode() === 'existing' ? Number(groupChoice()) : -1);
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

  /** Why the submit button is disabled, or '' when it is ready. */
  const blocker = () => {
    if (mode() === 'file') {
      if (!source.fileName()) return 'Choose a file to import';
      if (source.phoneColumn() < 0) return 'Choose a phone column';
    }
    if (pending().length === 0)
      return mode() === 'paste' ? 'Paste at least one number' : 'No rows have a phone number';
    if (groupMode() === 'existing' && existingGroupId() < 0) return 'Choose a group';
    if (groupMode() === 'new' && !newGroupName().trim()) return 'Name the new group';
    return '';
  };

  const ids = {
    paste: createUniqueId(),
    pasteHint: createUniqueId(),
    newGroup: createUniqueId()
  };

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
    setGroupChoice('none');
    setResult(null);
    setSubmittedLabels([]);
  };

  return (
    <Show
      when={result()}
      fallback={
        <div class="space-y-6">
          <ImportSection step={1} title="Source">
            <Segmented
              mode="tabs"
              size="sm"
              label="Import source"
              value={mode()}
              onChange={setMode}
              options={[
                { value: 'file' as const, label: 'Upload file', icon: FileText },
                { value: 'paste' as const, label: 'Paste numbers', icon: Type }
              ]}
            />
            <Show
              when={mode() === 'file'}
              fallback={
                <div>
                  <label for={ids.paste} class={FIELD_LABEL_CLASS}>
                    Phone numbers
                  </label>
                  <textarea
                    id={ids.paste}
                    aria-describedby={ids.pasteHint}
                    class="w-full h-36 bg-[#111b21] border border-[#2a3942] rounded-xl p-3 text-xs font-mono text-[#e9edef] placeholder-[#8696a0] focus:outline-none focus:border-[#00a884] focus-visible:ring-2 focus-visible:ring-[#00a884]/40 resize-y"
                    placeholder={'+1 415 555 2671\n628123456789, Budi\n0812-3456-7890'}
                    value={pasteText()}
                    onInput={(e) => setPasteText(e.currentTarget.value)}
                  />
                  <p id={ids.pasteHint} class={HINT_CLASS}>
                    One number per line. Add a name after a comma, semicolon or tab.
                  </p>
                </div>
              }
            >
              <FilePickerField source={source} />
            </Show>
          </ImportSection>

          <Show when={mode() === 'file' && source.table().headers.length > 0}>
            <ImportSection step={2} title="Columns">
              <HeaderRowToggle source={source} />
              <div class="grid grid-cols-1 sm:grid-cols-2 gap-3">
                <ColumnSelect
                  label="Phone column"
                  headers={source.table().headers}
                  value={source.phoneColumn()}
                  onChange={source.setPhoneColumn}
                />
                <ColumnSelect
                  label="Name column"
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
                phoneColumn={source.phoneColumn()}
                nameColumn={source.nameColumn()}
              />
            </ImportSection>
          </Show>

          <ImportSection
            step={mode() === 'file' && source.table().headers.length > 0 ? 3 : 2}
            title="Options"
          >
            <div class="grid grid-cols-1 sm:grid-cols-2 gap-3">
              <CountryCodeSelect
                value={countryCode()}
                onChange={setCountryCode}
                localCount={countLocalNumbers(pending().map((p) => p.phone_number))}
              />
              <OptionSelect
                label="Link to account"
                placeholder="Contacts archive only"
                value={accountId()}
                onChange={setAccountId}
                options={[
                  { value: '', label: 'Contacts archive only' },
                  ...accounts().map((a) => ({
                    value: a.account_id,
                    label: a.account_id,
                    detail: a.phone_number ? phoneText(`+${a.phone_number}`) : undefined
                  }))
                ]}
              />
            </div>

            <div class="grid grid-cols-1 sm:grid-cols-2 gap-3 items-start">
              <OptionSelect
                label="Add to group"
                placeholder="Don't add to a group"
                value={groupChoice()}
                onChange={setGroupChoice}
                options={[
                  { value: 'none', label: "Don't add to a group" },
                  ...contactGroups().map((g) => ({
                    value: String(g.id),
                    label: g.name,
                    detail: String(g.member_count),
                    swatch: groupColor(g)
                  })),
                  { value: 'new', label: 'New group…' }
                ]}
              />
              <Show when={groupMode() === 'new'}>
                <div>
                  <label for={ids.newGroup} class={FIELD_LABEL_CLASS}>
                    New group name
                  </label>
                  <input
                    id={ids.newGroup}
                    type="text"
                    class={TEXT_INPUT_CLASS}
                    placeholder="Webinar attendees 2026"
                    value={newGroupName()}
                    onInput={(e) => setNewGroupName(e.currentTarget.value)}
                  />
                </div>
              </Show>
            </div>
          </ImportSection>

          <div class="modal-footer">
            <span
              aria-live="polite"
              class={`text-xs ${blocker() ? 'text-[#8696a0]' : 'text-[#e9edef]'}`}
            >
              {blocker() || `${pending().length} contact${pending().length === 1 ? '' : 's'} ready`}
            </span>
            <div class="ml-auto flex items-center gap-2.5">
              <button
                type="button"
                class="btn-cancel h-8 px-3.5 text-xs font-medium rounded-lg cursor-pointer"
                onClick={props.onClose}
              >
                Cancel
              </button>
              <button
                type="button"
                class="btn-accent h-8 px-3.5 text-xs font-medium rounded-lg cursor-pointer flex items-center gap-1.5"
                disabled={!canSubmit()}
                onClick={handleSubmit}
              >
                {/* The count is in the footer status beside it. */}
                <FileUp size={13} />
                {submitting() ? 'Importing…' : 'Import'}
              </button>
            </div>
          </div>
        </div>
      }
    >
      {(res) => (
        <div class="space-y-4">
          <ImportSuccess
            title={`Imported ${res().imported} of ${submittedLabels().length} contact${
              submittedLabels().length === 1 ? '' : 's'
            }`}
          >
            <Show when={res().group}>
              {(group) => (
                <span class="flex items-center gap-1 text-[#8696a0]">
                  <Users size={11} />
                  Added to group "{group().name}" ({group().member_count} member
                  {group().member_count === 1 ? '' : 's'})
                </span>
              )}
            </Show>
          </ImportSuccess>
          <InvalidRowsPanel
            invalid={res().invalid}
            describeRow={(row) => submittedLabels()[row] ?? `Row ${row + 1}`}
          />
          <div class="modal-footer justify-end!">
            <button
              type="button"
              class="btn-cancel h-8 px-3.5 text-xs font-medium rounded-lg cursor-pointer"
              onClick={startOver}
            >
              Import more
            </button>
            <button
              type="button"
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
