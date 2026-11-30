import { createSignal, createMemo, createUniqueId, Show, For } from 'solid-js';
import type { Accessor, Setter } from 'solid-js';
import type { JSX } from '@solidjs/web';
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
import { AlertTriangle, Check, CheckCircle2, FileText, FileUp, RefreshCw } from '../../icons';

export const FIELD_LABEL_CLASS = 'block text-xs font-medium text-[#aebac1] mb-1.5';
export const SECTION_TITLE_CLASS = 'text-sm font-semibold text-[#e9edef] m-0';
export const HINT_CLASS = 'text-[11px] text-[#8696a0] mt-1';
export const SELECT_CLASS =
  'w-full h-8 bg-[#111b21] border border-[#2a3942] rounded-lg px-2.5 text-xs text-[#e9edef] focus:outline-none focus:border-[#00a884] focus-visible:ring-2 focus-visible:ring-[#00a884]/40 disabled:opacity-50 disabled:cursor-not-allowed cursor-pointer';
export const TEXT_INPUT_CLASS =
  'w-full h-8 bg-[#111b21] border border-[#2a3942] rounded-lg px-2.5 text-xs text-[#e9edef] placeholder-[#8696a0] focus:outline-none focus:border-[#00a884] focus-visible:ring-2 focus-visible:ring-[#00a884]/40';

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

/** Numbered form section ("1 Source", "2 Columns", ...). */
export function ImportSection(props: { step: number; title: string; children: JSX.Element }) {
  const id = createUniqueId();
  return (
    <section aria-labelledby={id} class="space-y-3">
      <div class="flex items-center gap-2">
        <span
          aria-hidden="true"
          class="w-5 h-5 rounded-full border border-[#2a3942] text-[11px] font-semibold text-[#8696a0] flex items-center justify-center shrink-0"
        >
          {props.step}
        </span>
        <h3 id={id} class={SECTION_TITLE_CLASS}>
          {props.title}
        </h3>
      </div>
      <div class="space-y-3">{props.children}</div>
    </section>
  );
}

export interface SegmentOption<T extends string> {
  value: T;
  label: string;
  icon?: JSX.Element;
}

/** Radio group rendered as a segmented control, with roving focus and arrow keys. */
export function SegmentedControl<T extends string>(props: {
  label: string;
  options: SegmentOption<T>[];
  value: T;
  onChange: (value: T) => void;
}) {
  const refs: HTMLButtonElement[] = [];
  const move = (from: number, delta: number) => {
    const n = props.options.length;
    const next = (from + delta + n) % n;
    props.onChange(props.options[next].value);
    refs[next]?.focus();
  };
  return (
    <div role="radiogroup" aria-label={props.label} class="segmented">
      <For each={props.options}>
        {(opt, i) => (
          <button
            ref={(el) => (refs[i()] = el)}
            type="button"
            role="radio"
            aria-checked={props.value === opt.value ? 'true' : 'false'}
            tabindex={props.value === opt.value ? 0 : -1}
            class="segmented-option"
            onClick={() => props.onChange(opt.value)}
            onKeyDown={(e) => {
              if (e.key === 'ArrowRight' || e.key === 'ArrowDown') {
                e.preventDefault();
                move(i(), 1);
              } else if (e.key === 'ArrowLeft' || e.key === 'ArrowUp') {
                e.preventDefault();
                move(i(), -1);
              }
            }}
          >
            {opt.icon}
            <span>{opt.label}</span>
          </button>
        )}
      </For>
    </div>
  );
}

export function FilePickerField(props: { source: SpreadsheetSource }) {
  let inputRef: HTMLInputElement | undefined;
  const [dragOver, setDragOver] = createSignal(false);
  const errorId = createUniqueId();

  const pick = (file: File | undefined) => {
    if (file) props.source.loadFile(file);
  };
  const open = () => inputRef?.click();
  const dropHandlers = {
    onDragOver: (e: DragEvent) => {
      e.preventDefault();
      setDragOver(true);
    },
    onDragLeave: () => setDragOver(false),
    onDrop: (e: DragEvent) => {
      e.preventDefault();
      setDragOver(false);
      pick(e.dataTransfer?.files?.[0]);
    }
  };

  return (
    <div>
      <input
        ref={inputRef}
        type="file"
        accept={SPREADSHEET_ACCEPT}
        class="hidden"
        tabindex={-1}
        aria-hidden="true"
        onChange={(e) => {
          pick(e.currentTarget.files?.[0]);
          e.currentTarget.value = '';
        }}
      />
      <Show
        when={props.source.fileName()}
        fallback={
          <div
            role="button"
            tabindex={0}
            aria-label="Choose a spreadsheet file"
            aria-describedby={props.source.error() ? errorId : undefined}
            aria-busy={props.source.loading() ? 'true' : undefined}
            class={`focus-ring w-full rounded-xl border border-dashed px-4 py-6 flex flex-col items-center justify-center gap-1.5 text-center cursor-pointer transition-colors ${
              dragOver()
                ? 'border-[#00a884] bg-[#00a884]/10'
                : props.source.error()
                  ? 'border-[#f15c6d]/60 bg-[#111b21]'
                  : 'border-[#2a3942] bg-[#111b21] hover:border-[#8696a0]'
            }`}
            onClick={open}
            onKeyDown={(e) => {
              if (e.key === 'Enter' || e.key === ' ') {
                e.preventDefault();
                open();
              }
            }}
            {...dropHandlers}
          >
            <Show
              when={!props.source.loading()}
              fallback={<RefreshCw size={18} class="text-[#8696a0] animate-spin" />}
            >
              <FileUp size={18} class="text-[#8696a0]" />
            </Show>
            <span class="text-xs font-medium text-[#e9edef]">
              {props.source.loading()
                ? 'Reading file...'
                : dragOver()
                  ? 'Drop to load this file'
                  : 'Choose or drop a .csv, .xlsx or .xls file'}
            </span>
            <span class="text-[11px] text-[#8696a0]">Only the first worksheet is read</span>
          </div>
        }
      >
        <div
          class={`w-full rounded-xl border px-3.5 py-3 flex items-center gap-3 transition-colors ${
            dragOver() ? 'border-[#00a884] bg-[#00a884]/10' : 'border-[#2a3942] bg-[#111b21]'
          }`}
          {...dropHandlers}
        >
          <FileText size={18} class="text-[#8696a0] shrink-0" />
          <div class="min-w-0 flex-1">
            <p class="text-xs font-medium text-[#e9edef] truncate m-0">{props.source.fileName()}</p>
            <p class="text-[11px] text-[#8696a0] m-0">
              {props.source.table().rows.length} data row(s)
            </p>
          </div>
          <button
            type="button"
            class="btn-cancel h-7 px-3 text-xs font-medium rounded-lg cursor-pointer shrink-0"
            disabled={props.source.loading()}
            onClick={open}
          >
            {props.source.loading() ? 'Reading...' : 'Replace file'}
          </button>
        </div>
      </Show>
      <Show when={props.source.error()}>
        <p
          id={errorId}
          role="alert"
          class="flex items-start gap-1.5 text-xs text-[#f15c6d] mt-2 p-2.5 rounded-lg border border-[#f15c6d]/40 bg-[#f15c6d]/10"
        >
          <AlertTriangle size={13} class="shrink-0 mt-0.5" />
          <span>{props.source.error()}</span>
        </p>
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
  const id = createUniqueId();
  return (
    <div class="min-w-0">
      <label for={id} class={FIELD_LABEL_CLASS}>
        {props.label}
        <Show when={props.optional}>
          <span class="text-[#8696a0] font-normal"> (optional)</span>
        </Show>
      </label>
      <select
        id={id}
        class={SELECT_CLASS}
        aria-required={props.optional ? undefined : 'true'}
        value={String(props.value)}
        onChange={(e) => props.onChange(Number(e.currentTarget.value))}
      >
        <option value="-1" selected={props.value === -1}>
          {props.optional ? 'None' : 'Select a column'}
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
      <Checkbox.Input class="sr-only peer" />
      <Checkbox.Control class="w-4 h-4 rounded border border-[#2a3942] bg-[#182229] flex items-center justify-center shrink-0 peer-focus-visible:outline-2 peer-focus-visible:outline-offset-2 peer-focus-visible:outline-[#00a884]">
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

export function PreviewTable(props: {
  headers: string[];
  rows: string[][];
  total: number;
  phoneColumn: number;
  nameColumn: number;
}) {
  const captionId = createUniqueId();
  const role = (i: number) =>
    i === props.phoneColumn ? 'Phone' : i === props.nameColumn ? 'Name' : '';
  const phoneEmpty = (row: string[]) =>
    props.phoneColumn >= 0 && !(row[props.phoneColumn] || '').trim();
  return (
    <div>
      <p id={captionId} class={FIELD_LABEL_CLASS}>
        Preview, first {Math.min(props.rows.length, props.total)} of {props.total} row(s)
      </p>
      <div class="max-h-48 overflow-auto border border-[#2a3942] rounded-xl bg-[#111b21]">
        <table aria-labelledby={captionId} class="w-full text-[11px] text-left border-collapse">
          <thead class="sticky top-0 z-1 bg-[#182229]">
            <tr>
              <For each={props.headers} keyed={false}>
                {(h, i) => (
                  <th
                    scope="col"
                    class={`px-2.5 py-1.5 font-semibold whitespace-nowrap border-b border-[#2a3942] ${
                      role(i) ? 'text-[#e9edef] bg-[#202c33]' : 'text-[#8696a0]'
                    }`}
                  >
                    {h()}
                    <Show when={role(i)}>
                      <span class="ml-1.5 px-1.5 py-px rounded text-[10px] font-medium text-[#00a884] border border-[#00a884]/40">
                        {role(i)}
                      </span>
                    </Show>
                  </th>
                )}
              </For>
            </tr>
          </thead>
          <tbody>
            <For each={props.rows} keyed={false}>
              {(row) => (
                <tr
                  class={`border-b border-[#2a3942]/40 last:border-b-0 ${
                    phoneEmpty(row()) ? 'bg-[#f15c6d]/8' : ''
                  }`}
                  title={phoneEmpty(row()) ? 'Skipped: phone cell is empty' : undefined}
                >
                  <For each={row()} keyed={false}>
                    {(cell, i) => (
                      <td
                        class={`px-2.5 py-1.5 whitespace-nowrap max-w-48 truncate ${
                          role(i) ? 'bg-[#202c33]/50 text-[#e9edef]' : 'text-[#aebac1]'
                        }`}
                      >
                        <Show
                          when={!(i === props.phoneColumn && phoneEmpty(row()))}
                          fallback={<span class="text-[#f15c6d]">Empty, skipped</span>}
                        >
                          {cell()}
                        </Show>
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

/** Numbers with a local trunk prefix (`0812…`, not `00…`), which need a default country code. */
export function countLocalNumbers(phones: string[]): number {
  return phones.filter((p) => /^0(?!0)/.test(p.replace(/[^\d+]/g, ''))).length;
}

export function CountryCodeInput(props: {
  value: string;
  onInput: (value: string) => void;
  /** How many rows start with a local 0; shown as a warning while no code is set. */
  localCount: number;
}) {
  const id = createUniqueId();
  return (
    <div>
      <label for={id} class={FIELD_LABEL_CLASS}>
        Default country code <span class="text-[#8696a0] font-normal">(optional)</span>
      </label>
      <div class="flex items-center gap-1.5">
        <span aria-hidden="true" class="text-xs font-mono text-[#8696a0]">
          +
        </span>
        <input
          id={id}
          type="text"
          inputmode="numeric"
          maxlength={3}
          placeholder="e.g. 62"
          aria-describedby={`${id}-hint`}
          class={`${TEXT_INPUT_CLASS} font-mono w-24`}
          value={props.value}
          onInput={(e) => {
            const v = sanitizeCountryCode(e.currentTarget.value);
            e.currentTarget.value = v;
            props.onInput(v);
          }}
        />
      </div>
      <Show
        when={props.value === '' && props.localCount > 0}
        fallback={
          <p id={`${id}-hint`} class={HINT_CLASS}>
            Applied to local numbers that start with 0. Numbers with + or 00 are kept as they are.
          </p>
        }
      >
        <p id={`${id}-hint`} role="status" class={`${HINT_CLASS} text-[#ffbc38]!`}>
          {props.localCount} number{props.localCount === 1 ? '' : 's'} start
          {props.localCount === 1 ? 's' : ''} with 0 and will be skipped unless you set a country
          code.
        </p>
      </Show>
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
        <ul class="max-h-40 overflow-y-auto space-y-1 m-0 p-0 list-none">
          <For each={props.invalid}>
            {(item) => (
              <li class="text-[11px] flex items-baseline gap-2">
                <span class="text-[#8696a0] shrink-0">{props.describeRow(item.row)}</span>
                <span class="font-mono text-[#e9edef] shrink-0">{item.phone || '(empty)'}</span>
                <span class="text-[#8696a0] truncate">{item.reason}</span>
              </li>
            )}
          </For>
        </ul>
      </div>
    </Show>
  );
}

/** Success banner shown after an import finishes. */
export function ImportSuccess(props: { title: string; children?: JSX.Element }) {
  return (
    <div
      role="status"
      class="flex items-start gap-3 p-3 rounded-xl border border-[#00a884]/40 bg-[#00a884]/10"
    >
      <CheckCircle2 size={18} class="text-[#00a884] shrink-0 mt-0.5" />
      <div class="min-w-0 text-xs space-y-0.5">
        <strong class="block text-[#e9edef]">{props.title}</strong>
        {props.children}
      </div>
    </div>
  );
}
