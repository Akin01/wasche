import { createSignal, createMemo, Show, For } from 'solid-js';
import type { Accessor, Setter } from 'solid-js';
import { Checkbox } from '@kobalte/core/checkbox';
import type { ImportInvalidRow } from '../types';
import type { ParsedTable } from './spreadsheet';
import {
  SPREADSHEET_ACCEPT,
  buildTable,
  detectNameColumn,
  detectPhoneColumn,
  firstRowLooksLikeHeader,
  readSpreadsheetFile,
  sanitizeCountryCode
} from './spreadsheet';
import { AlertTriangle, Check, FileUp, RefreshCw } from '../../icons';

export const FIELD_LABEL_CLASS =
  'block text-[11px] font-semibold uppercase tracking-wider text-[#8696a0] mb-1.5';
export const SELECT_CLASS =
  'w-full h-8 bg-[#111b21] border border-[#2a3942] rounded-lg px-2.5 text-xs text-[#e9edef] focus:outline-none focus:border-[#00a884] cursor-pointer';
export const TEXT_INPUT_CLASS =
  'w-full h-8 bg-[#111b21] border border-[#2a3942] rounded-lg px-2.5 text-xs text-[#e9edef] placeholder-[#8696a0] focus:outline-none focus:border-[#00a884]';

/** File-backed table state with auto-detected phone/name columns. */
export interface SpreadsheetSource {
  fileName: Accessor<string>;
  table: Accessor<ParsedTable>;
  hasHeader: Accessor<boolean>;
  changeHasHeader: (hasHeader: boolean) => void;
  phoneColumn: Accessor<number>;
  setPhoneColumn: Setter<number>;
  nameColumn: Accessor<number>;
  setNameColumn: Setter<number>;
  loading: Accessor<boolean>;
  error: Accessor<string>;
  loadFile: (file: File) => Promise<void>;
  reset: () => void;
}

export function createSpreadsheetSource(): SpreadsheetSource {
  const [fileName, setFileName] = createSignal('');
  const [matrix, setMatrix] = createSignal<string[][]>([]);
  const [hasHeader, setHasHeader] = createSignal(true);
  const [phoneColumn, setPhoneColumn] = createSignal(-1);
  const [nameColumn, setNameColumn] = createSignal(-1);
  const [loading, setLoading] = createSignal(false);
  const [error, setError] = createSignal('');
  const table = createMemo(() => buildTable(matrix(), hasHeader()));

  const detect = (m: string[][], header: boolean) => {
    const t = buildTable(m, header);
    const phone = detectPhoneColumn(t);
    setPhoneColumn(phone);
    setNameColumn(detectNameColumn(t, phone));
  };

  const loadFile = async (file: File) => {
    setLoading(true);
    setError('');
    try {
      const m = await readSpreadsheetFile(file);
      const header = firstRowLooksLikeHeader(m);
      setFileName(file.name);
      setMatrix(m);
      setHasHeader(header);
      detect(m, header);
      if (m.length === 0) setError('The first sheet of this file is empty.');
    } catch (e: unknown) {
      const msg = e instanceof Error ? e.message : String(e);
      setError(`Could not read ${file.name}: ${msg}`);
      setFileName('');
      setMatrix([]);
    } finally {
      setLoading(false);
    }
  };

  const changeHasHeader = (header: boolean) => {
    setHasHeader(header);
    detect(matrix(), header);
  };

  const reset = () => {
    setFileName('');
    setMatrix([]);
    setHasHeader(true);
    setPhoneColumn(-1);
    setNameColumn(-1);
    setError('');
  };

  return {
    fileName,
    table,
    hasHeader,
    changeHasHeader,
    phoneColumn,
    setPhoneColumn,
    nameColumn,
    setNameColumn,
    loading,
    error,
    loadFile,
    reset
  };
}

export function FilePickerField(props: { source: SpreadsheetSource }) {
  let inputRef: HTMLInputElement | undefined;
  const [dragOver, setDragOver] = createSignal(false);

  const pick = (file: File | undefined) => {
    if (file) props.source.loadFile(file);
  };

  return (
    <div>
      <input
        ref={inputRef}
        type="file"
        accept={SPREADSHEET_ACCEPT}
        class="hidden"
        onChange={(e) => {
          pick(e.currentTarget.files?.[0]);
          e.currentTarget.value = '';
        }}
      />
      <div
        role="button"
        tabindex={0}
        class={`w-full rounded-xl border border-dashed px-4 py-5 flex flex-col items-center justify-center gap-1.5 text-center cursor-pointer transition-colors ${
          dragOver()
            ? 'border-[#00a884] bg-[#00a884]/10'
            : 'border-[#2a3942] bg-[#111b21] hover:border-[#00a884]'
        }`}
        onClick={() => inputRef?.click()}
        onKeyDown={(e) => {
          if (e.key === 'Enter' || e.key === ' ') {
            e.preventDefault();
            inputRef?.click();
          }
        }}
        onDragOver={(e) => {
          e.preventDefault();
          setDragOver(true);
        }}
        onDragLeave={() => setDragOver(false)}
        onDrop={(e) => {
          e.preventDefault();
          setDragOver(false);
          pick(e.dataTransfer?.files?.[0]);
        }}
      >
        <Show
          when={!props.source.loading()}
          fallback={<RefreshCw size={18} class="text-[#00a884] animate-spin" />}
        >
          <FileUp size={18} class="text-[#00a884]" />
        </Show>
        <span class="text-xs font-medium text-[#e9edef]">
          {props.source.fileName() || 'Choose or drop a .csv, .xlsx or .xls file'}
        </span>
        <span class="text-[11px] text-[#8696a0]">
          <Show when={props.source.fileName()} fallback="The first worksheet is imported">
            {props.source.table().rows.length} data row(s) • click to replace
          </Show>
        </span>
      </div>
      <Show when={props.source.error()}>
        <p class="text-[11px] text-[#f15c6d] mt-1.5">{props.source.error()}</p>
      </Show>
    </div>
  );
}

export function ColumnSelect(props: {
  label: string;
  headers: string[];
  value: number;
  onChange: (index: number) => void;
  optional?: boolean;
}) {
  return (
    <div class="min-w-0">
      <label class={FIELD_LABEL_CLASS}>
        {props.label}
        {props.optional ? '' : ' *'}
      </label>
      <select
        class={SELECT_CLASS}
        value={String(props.value)}
        onChange={(e) => props.onChange(Number(e.currentTarget.value))}
      >
        <option value="-1" selected={props.value === -1}>
          {props.optional ? '— None —' : '— Select column —'}
        </option>
        <For each={props.headers} keyed={false}>
          {(h, i) => (
            <option value={String(i)} selected={i === props.value}>
              {h()}
            </option>
          )}
        </For>
      </select>
    </div>
  );
}

export function HeaderRowToggle(props: { source: SpreadsheetSource }) {
  return (
    <Checkbox
      checked={props.source.hasHeader()}
      onChange={(checked) => props.source.changeHasHeader(checked)}
      class="flex items-center gap-2 cursor-pointer select-none"
    >
      <Checkbox.Input class="sr-only" />
      <Checkbox.Control class="w-4 h-4 rounded border border-[#2a3942] bg-[#182229] flex items-center justify-center shrink-0">
        <Checkbox.Indicator>
          <Check size={11} class="text-[#00a884]" />
        </Checkbox.Indicator>
      </Checkbox.Control>
      <Checkbox.Label class="text-xs text-[#e9edef] cursor-pointer">
        First row contains column headers
      </Checkbox.Label>
    </Checkbox>
  );
}

export function PreviewTable(props: { headers: string[]; rows: string[][]; total: number }) {
  return (
    <div>
      <span class={FIELD_LABEL_CLASS}>
        Preview ({Math.min(props.rows.length, props.total)} of {props.total} row(s))
      </span>
      <div class="max-h-48 overflow-auto border border-[#2a3942] rounded-xl bg-[#111b21]">
        <table class="w-full text-[11px] text-left border-collapse">
          <thead class="sticky top-0 bg-[#182229]">
            <tr>
              <For each={props.headers} keyed={false}>
                {(h) => (
                  <th class="px-2.5 py-1.5 font-semibold text-[#8696a0] whitespace-nowrap border-b border-[#2a3942]">
                    {h()}
                  </th>
                )}
              </For>
            </tr>
          </thead>
          <tbody>
            <For each={props.rows} keyed={false}>
              {(row) => (
                <tr class="border-b border-[#2a3942]/40 last:border-b-0">
                  <For each={row()} keyed={false}>
                    {(cell) => (
                      <td class="px-2.5 py-1.5 text-[#e9edef] whitespace-nowrap max-w-48 truncate">
                        {cell()}
                      </td>
                    )}
                  </For>
                </tr>
              )}
            </For>
          </tbody>
        </table>
      </div>
    </div>
  );
}

export function CountryCodeInput(props: { value: string; onInput: (value: string) => void }) {
  return (
    <div>
      <label class={FIELD_LABEL_CLASS}>Default Country Code</label>
      <div class="flex items-center gap-1.5">
        <span class="text-xs font-mono text-[#8696a0]">+</span>
        <input
          type="text"
          inputmode="numeric"
          maxlength={3}
          placeholder="e.g. 62"
          class={`${TEXT_INPUT_CLASS} font-mono w-24`}
          value={props.value}
          onInput={(e) => {
            const v = sanitizeCountryCode(e.currentTarget.value);
            e.currentTarget.value = v;
            props.onInput(v);
          }}
        />
      </div>
      <p class="text-[10.5px] text-[#8696a0] mt-1">
        Optional. Applied to local numbers with a leading 0 (e.g. 0812…). Numbers with + or 00 are
        kept as-is.
      </p>
    </div>
  );
}

export function InvalidRowsPanel(props: {
  invalid: ImportInvalidRow[];
  describeRow: (row: number) => string;
}) {
  return (
    <Show when={props.invalid.length > 0}>
      <div class="p-3 rounded-xl border border-[#f15c6d]/40 bg-[#f15c6d]/10 space-y-2">
        <div class="flex items-center gap-1.5 text-xs font-semibold text-[#f15c6d]">
          <AlertTriangle size={13} />
          <span>{props.invalid.length} row(s) skipped</span>
        </div>
        <div class="max-h-40 overflow-y-auto space-y-1">
          <For each={props.invalid}>
            {(item) => (
              <div class="text-[11px] flex items-baseline gap-2">
                <span class="text-[#8696a0] shrink-0">{props.describeRow(item.row)}</span>
                <span class="font-mono text-[#e9edef] shrink-0">{item.phone || '(empty)'}</span>
                <span class="text-[#8696a0] truncate">{item.reason}</span>
              </div>
            )}
          </For>
        </div>
      </div>
    </Show>
  );
}
