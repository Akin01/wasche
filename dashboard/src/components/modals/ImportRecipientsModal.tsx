import { createSignal, createMemo, Show, For } from 'solid-js';
import { importCampaignRecipients } from '../store';
import type { RecipientImportResult } from '../store';
import { extraColumnKeys } from '../import/spreadsheet';
import {
  ColumnSelect,
  CountryCodeInput,
  FIELD_LABEL_CLASS,
  FilePickerField,
  HeaderRowToggle,
  InvalidRowsPanel,
  PreviewTable,
  createSpreadsheetSource
} from '../import/ImportFields';
import { CheckCircle2 } from '../../icons';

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
        <div class="space-y-4">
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
            <div>
              <span class={FIELD_LABEL_CLASS}>Template Variables From Other Columns</span>
              <Show
                when={customKeys().length > 0}
                fallback={
                  <p class="text-[11px] text-[#8696a0]">
                    No extra columns. Add columns like discount or invoice_no to personalize the
                    template.
                  </p>
                }
              >
                <div class="flex items-center gap-1.5 flex-wrap">
                  <For each={customKeys()}>
                    {(k) => (
                      <span class="h-6 px-2 rounded-md text-[11px] font-mono text-[#00a884] bg-[#182229] border border-[#2a3942] flex items-center">
                        {`{{${k.key}}}`}
                      </span>
                    )}
                  </For>
                </div>
              </Show>
            </div>
            <PreviewTable
              headers={source.table().headers}
              rows={source.table().rows.slice(0, 5)}
              total={source.table().rows.length}
            />
          </Show>

          <CountryCodeInput value={countryCode()} onInput={setCountryCode} />

          <div class="flex items-center justify-between pt-3 border-t border-[#222d34]">
            <span class="text-xs text-[#8696a0]">
              <Show
                when={source.phoneColumn() >= 0 || !source.fileName()}
                fallback={<span class="text-[#f15c6d]">Select the phone number column</span>}
              >
                {pending().length} recipient(s) ready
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
                {submitting() ? 'Importing...' : `Import ${pending().length} Recipients`}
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
            <div class="min-w-0 text-xs space-y-0.5">
              <strong class="block text-[#e9edef]">
                Added {res().added} of {submittedLabels().length} recipient(s) to the campaign
              </strong>
              <span class="block text-[#8696a0]">
                {res().seeded} contact(s) saved to the contacts archive
              </span>
            </div>
          </div>
          <InvalidRowsPanel
            invalid={res().invalid}
            describeRow={(row) => submittedLabels()[row] ?? `Row ${row + 1}`}
          />
          <div class="flex items-center justify-end pt-3 border-t border-[#222d34]">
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
