import { createSignal, createMemo, Show, For } from 'solid-js';
import { importCampaignRecipients } from '../store';
import type { RecipientImportResult } from '../store';
import { extraColumnKeys } from '../import/spreadsheet';
import {
  ColumnSelect,
  CountryCodeSelect,
  countLocalNumbers,
  FIELD_LABEL_CLASS,
  FilePickerField,
  HINT_CLASS,
  HeaderRowToggle,
  ImportSection,
  ImportSuccess,
  InvalidRowsPanel,
  PreviewTable,
  createSpreadsheetSource
} from '../import/ImportFields';

interface PendingRecipient {
  phone_number: string;
  display_name?: string;
  custom_fields?: Record<string, string>;
  label: string;
}

export default function ImportRecipientsModal(props: { campaignId: number; onClose: () => void }) {
  const source = createSpreadsheetSource();
  const [countryCode, setCountryCode] = createSignal('');
  const [submitting, setSubmitting] = createSignal(false);
  const [result, setResult] = createSignal<RecipientImportResult | null>(null);
  const [submittedLabels, setSubmittedLabels] = createSignal<string[]>([]);

  const customKeys = createMemo(() =>
    extraColumnKeys(source.table(), source.phoneColumn(), source.nameColumn())
  );

  const pending = createMemo<PendingRecipient[]>(() => {
    const phoneCol = source.phoneColumn();
    if (phoneCol < 0) return [];
    const nameCol = source.nameColumn();
    const keys = customKeys();
    const table = source.table();
    const out: PendingRecipient[] = [];
    table.rows.forEach((row, i) => {
      const phone = (row[phoneCol] || '').trim();
      if (!phone) return;
      const name = nameCol >= 0 ? (row[nameCol] || '').trim() : '';
      const fields: Record<string, string> = {};
      for (const { index, key } of keys) fields[key] = (row[index] || '').trim();
      out.push({
        phone_number: phone,
        display_name: name || undefined,
        custom_fields: keys.length > 0 ? fields : undefined,
        label: `Line ${table.lineNumbers[i]}`
      });
    });
    return out;
  });

  const canSubmit = () => !submitting() && pending().length > 0;

  /** Why the submit button is disabled, or '' when it is ready. */
  const blocker = () => {
    if (!source.fileName()) return 'Choose a file to import';
    if (source.phoneColumn() < 0) return 'Choose a phone column';
    if (pending().length === 0) return 'No rows have a phone number';
    return '';
  };

  const handleSubmit = async () => {
    if (!canSubmit()) return;
    const list = pending();
    setSubmitting(true);
    const res = await importCampaignRecipients(
      props.campaignId,
      list.map(({ phone_number, display_name, custom_fields }) => ({
        phone_number,
        display_name,
        custom_fields
      })),
      countryCode() || undefined
    );
    setSubmitting(false);
    if (res) {
      setSubmittedLabels(list.map((r) => r.label));
      setResult(res);
    }
  };

  return (
    <Show
      when={result()}
      fallback={
        <div class="space-y-6">
          <ImportSection step={1} title="Source">
            <FilePickerField source={source} />
          </ImportSection>

          <Show when={source.table().headers.length > 0}>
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
              <div>
                <p class={FIELD_LABEL_CLASS}>Template variables from other columns</p>
                <Show
                  when={customKeys().length > 0}
                  fallback={
                    <p class={HINT_CLASS}>
                      No extra columns. Add columns like discount or invoice_no to personalize the
                      template.
                    </p>
                  }
                >
                  <ul class="flex items-center gap-1.5 flex-wrap m-0 p-0 list-none">
                    <For each={customKeys()}>
                      {(k) => (
                        <li class="h-6 px-2 rounded-md text-[11px] font-mono text-[#e9edef] bg-[#111b21] border border-[#2a3942] flex items-center">
                          {`{{${k.key}}}`}
                        </li>
                      )}
                    </For>
                  </ul>
                </Show>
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

          <ImportSection step={source.table().headers.length > 0 ? 3 : 2} title="Options">
            <CountryCodeSelect
              value={countryCode()}
              onChange={setCountryCode}
              localCount={countLocalNumbers(pending().map((p) => p.phone_number))}
            />
          </ImportSection>

          <div class="modal-footer">
            <span
              aria-live="polite"
              class={`text-xs ${blocker() ? 'text-[#8696a0]' : 'text-[#e9edef]'}`}
            >
              {blocker() || `${pending().length} recipient(s) ready`}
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
                class="btn-accent h-8 px-3.5 text-xs font-medium rounded-lg cursor-pointer"
                disabled={!canSubmit()}
                onClick={handleSubmit}
              >
                {submitting() ? 'Importing...' : `Import ${pending().length} recipients`}
              </button>
            </div>
          </div>
        </div>
      }
    >
      {(res) => (
        <div class="space-y-4">
          <ImportSuccess
            title={`Added ${res().added} of ${submittedLabels().length} recipient(s) to the campaign`}
          >
            <span class="block text-[#8696a0]">
              {res().seeded} contact(s) saved to the contacts archive
            </span>
          </ImportSuccess>
          <InvalidRowsPanel
            invalid={res().invalid}
            describeRow={(row) => submittedLabels()[row] ?? `Row ${row + 1}`}
          />
          <div class="modal-footer justify-end!">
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
