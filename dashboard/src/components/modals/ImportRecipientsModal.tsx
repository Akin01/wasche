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
import { ChevronDown, Download } from '../../icons';

/** What a recipients sheet looks like: an example behind a disclosure, also offered as a CSV. */
const SAMPLE_HEADERS = ['phone', 'name', 'invoice_no', 'amount_due'];
const SAMPLE_ROWS = [
  ['+44 7700 900123', 'Alice Morgan', 'INV-001', '1250.00'],
  ['07700 900456', 'Emily Clarke', 'INV-002', '980.50']
];

function downloadSample() {
  const csv = [SAMPLE_HEADERS, ...SAMPLE_ROWS].map((r) => r.join(',')).join('\r\n');
  const url = URL.createObjectURL(new Blob([csv], { type: 'text/csv' }));
  const a = document.createElement('a');
  a.href = url;
  a.download = 'recipients-sample.csv';
  a.click();
  URL.revokeObjectURL(url);
}

/**
 * Collapsed by default: an open example table next to the drop area read as if it were the
 * user's own data. The toggle and the sample download stay one line until asked for.
 */
function FormatExample() {
  const [open, setOpen] = createSignal(false);
  const panelId = 'import-format-example';
  const role = (i: number) =>
    i === 0 ? 'Required' : i === 1 ? 'Optional' : `{${SAMPLE_HEADERS[i]}}`;
  return (
    <div>
      <div class="flex items-center justify-between gap-3">
        <button
          type="button"
          aria-expanded={open() ? 'true' : 'false'}
          aria-controls={panelId}
          class="h-7! px-1.5! -ml-1.5! rounded-md! text-xs! font-medium! flex items-center gap-1.5 bg-transparent! border-none! text-[#8696a0]! hover:text-[#e9edef]! cursor-pointer outline-none focus-visible:ring-2 focus-visible:ring-accent/70"
          onClick={() => setOpen(!open())}
        >
          <ChevronDown
            size={13}
            class={`transition-transform duration-150 ${open() ? '' : '-rotate-90'}`}
          />
          Which columns does the file need?
        </button>
        <button
          type="button"
          class="h-7! px-2! rounded-md! text-xs! font-medium! flex items-center gap-1.5 bg-transparent! border-none! text-[#00a884]! hover:text-[#00c49f]! cursor-pointer outline-none focus-visible:ring-2 focus-visible:ring-accent/70"
          onClick={downloadSample}
        >
          <Download size={12} />
          Sample CSV
        </button>
      </div>
      <Show when={open()}>
        <div
          id={panelId}
          class="mt-2 rounded-xl border border-dashed border-[#2a3942] overflow-hidden animate-fade"
        >
          <p class="text-[11px] font-semibold uppercase tracking-wider text-[#8696a0] m-0 px-3 pt-2.5">
            Example file
          </p>
          <div class="overflow-x-auto">
            <table class="w-full text-[11px] border-collapse">
              <thead>
                <tr>
                  <For each={SAMPLE_HEADERS}>
                    {(h, i) => (
                      <th class="text-left font-normal px-3 pt-2 pb-1.5 border-b border-[#2a3942]/60 whitespace-nowrap">
                        <span class="block font-mono text-[#e9edef]">{h}</span>
                        <span
                          class={`block text-[10px] mt-0.5 ${
                            i() === 0
                              ? 'text-[#00a884]'
                              : i() === 1
                                ? 'text-[#8696a0]'
                                : 'font-mono text-[#53bdeb]'
                          }`}
                        >
                          {role(i())}
                        </span>
                      </th>
                    )}
                  </For>
                </tr>
              </thead>
              <tbody>
                <For each={SAMPLE_ROWS}>
                  {(row) => (
                    <tr>
                      <For each={row}>
                        {(cell) => (
                          <td class="px-3 py-1.5 text-[#aebac1] whitespace-nowrap">{cell}</td>
                        )}
                      </For>
                    </tr>
                  )}
                </For>
              </tbody>
            </table>
          </div>
          <p class="text-[11px] text-[#8696a0] m-0 px-3 py-2 border-t border-[#2a3942]/60 leading-relaxed">
            Column names can differ; you match them after choosing the file. Every column besides
            phone and name becomes a template variable, like{' '}
            <code class="font-mono text-[#53bdeb]">{'{invoice_no}'}</code>.
          </p>
        </div>
      </Show>
    </div>
  );
}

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
            <Show when={!source.fileName()}>
              <FormatExample />
            </Show>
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
                          {`{${k.key}}`}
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
              {blocker() ||
                `${pending().length} recipient${pending().length === 1 ? '' : 's'} ready`}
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
                {submitting()
                  ? 'Importing...'
                  : pending().length > 0
                    ? `Import ${pending().length} recipient${pending().length === 1 ? '' : 's'}`
                    : 'Import recipients'}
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
