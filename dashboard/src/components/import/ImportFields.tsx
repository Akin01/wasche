import { createSignal, createMemo, createUniqueId, onSettled, Show, For } from 'solid-js';
import type { Accessor, Setter } from 'solid-js';
import type { JSX } from '@solidjs/web';
import { Checkbox } from '@kobalte/core/checkbox';
import { Popover } from '@kobalte/core/popover';
import { Select } from '@kobalte/core/select';
import { accounts } from '../store';
import { COUNTRIES, countryForNumber } from './countries';
import type { Country } from './countries';
import type { ImportInvalidRow } from '../types';
import type { ParsedTable } from './spreadsheet';
import {
  SPREADSHEET_ACCEPT,
  buildTable,
  detectNameColumn,
  detectPhoneColumn,
  firstRowLooksLikeHeader,
  readSpreadsheetFile
} from './spreadsheet';
import {
  AlertTriangle,
  Check,
  CheckCircle2,
  ChevronDown,
  FileText,
  FileUp,
  RefreshCw,
  Search
} from '../../icons';

export const FIELD_LABEL_CLASS = 'block text-xs font-medium text-[#aebac1] mb-1.5';
export const SECTION_TITLE_CLASS = 'text-sm font-semibold text-[#e9edef] m-0';
export const HINT_CLASS = 'text-[11px] text-[#8696a0] mt-1';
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
                  : 'Drop a .csv, .xlsx or .xls file here'}
            </span>
            <span class="text-[11px] text-[#8696a0]">Only the first worksheet is read</span>
            {/* Looks like a button so the drop area reads as clickable; the whole area is the control. */}
            <Show when={!props.source.loading() && !dragOver()}>
              <span
                aria-hidden="true"
                class="mt-1.5 h-7 px-3 rounded-lg border border-[#2a3942] bg-[#202c33] text-xs font-medium text-[#e9edef] flex items-center"
              >
                Browse files
              </span>
            </Show>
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

/**
 * Group color square inside a line of text. `align-middle` centers it on the lowercase x-height,
 * where the eye reads the middle of the label; flex centering puts it visibly too high.
 */
function OptionSwatch(props: { color?: string }) {
  return (
    <Show when={props.color}>
      {(color) => (
        <span
          aria-hidden="true"
          class="inline-block w-2 h-2 rounded-[3px] mr-2 align-middle ring-1 ring-inset ring-white/15"
          style={{ background: color() }}
        />
      )}
    </Show>
  );
}

export interface SelectOption {
  value: string;
  label: string;
  /** Secondary text on the right of the option (a count, a phone number). */
  detail?: string;
  /** Color square shown before the label (group color). */
  swatch?: string;
}

/** Styled single-choice dropdown (Kobalte Select) used by the import modals. */
export function OptionSelect(props: {
  label: JSX.Element;
  options: SelectOption[];
  value: string;
  onChange: (value: string) => void;
  /** Shown when no option matches `value`. */
  placeholder: string;
}) {
  const selected = () => props.options.find((o) => o.value === props.value);
  return (
    <Select<SelectOption>
      class="min-w-0"
      options={props.options}
      optionValue="value"
      optionTextValue="label"
      value={selected()}
      onChange={(o) => o && props.onChange(o.value)}
      placeholder={props.placeholder}
      itemComponent={(itemProps) => (
        <Select.Item
          item={itemProps.item}
          class="px-2.5 py-2 text-xs rounded-lg cursor-pointer flex items-center gap-2 text-[#e9edef] outline-none data-[highlighted]:bg-[#202c33]"
        >
          <Select.ItemLabel class="flex-1 truncate">
            <OptionSwatch color={itemProps.item.rawValue.swatch} />
            {itemProps.item.rawValue.label}
          </Select.ItemLabel>
          <Show when={itemProps.item.rawValue.detail}>
            <span class="text-[11px] text-[#8696a0] tabular-nums">
              {itemProps.item.rawValue.detail}
            </span>
          </Show>
          <Select.ItemIndicator>
            <Check size={13} class="text-[#00a884]" />
          </Select.ItemIndicator>
        </Select.Item>
      )}
    >
      <Select.Label class={FIELD_LABEL_CLASS}>{props.label}</Select.Label>
      <Select.Trigger class="w-full! h-8! px-2.5! flex! items-center! gap-2 bg-[#111b21]! border! border-[#2a3942]! rounded-lg! text-xs! font-normal! text-[#e9edef] cursor-pointer outline-none hover:border-[#3b4a54]! focus-visible:border-[#00a884]! focus-visible:ring-2 focus-visible:ring-[#00a884]/40">
        <Select.Value<SelectOption> class="flex-1 min-w-0 truncate text-left data-[placeholder-shown]:text-[#8696a0]">
          {(state) => (
            <>
              <OptionSwatch color={state.selectedOption()?.swatch} />
              {state.selectedOption()?.label}
            </>
          )}
        </Select.Value>
        <Select.Icon class="shrink-0 text-[#8696a0]">
          <ChevronDown size={14} />
        </Select.Icon>
      </Select.Trigger>
      <Select.Portal>
        <Select.Content class="bg-[#182229] border border-[#2a3942] rounded-xl shadow-dropdown p-1.5 z-[100] animate-popover">
          <Select.Listbox class="max-h-64 overflow-y-auto space-y-0.5 outline-none" />
        </Select.Content>
      </Select.Portal>
    </Select>
  );
}

export function ColumnSelect(props: {
  label: string;
  headers: string[];
  value: number;
  onChange: (index: number) => void;
  optional?: boolean;
}) {
  const options = () => [
    { value: '-1', label: props.optional ? 'None' : 'Select a column' },
    ...props.headers.map((h, i) => ({ value: String(i), label: h || `Column ${i + 1}` }))
  ];
  return (
    <OptionSelect
      label={
        <>
          {props.label}
          <Show when={props.optional}>
            <span class="text-[#8696a0] font-normal"> (optional)</span>
          </Show>
        </>
      }
      options={options()}
      value={String(props.value)}
      onChange={(v) => props.onChange(Number(v))}
      placeholder="Select a column"
    />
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

const COUNTRY_STORAGE_KEY = 'wasche_import_country';
/** First option: imported numbers already carry their country code. */
const NO_COUNTRY: Country = { iso: '', name: 'No default code', dial: '' };
const COUNTRY_OPTIONS = [NO_COUNTRY, ...COUNTRIES];

/** Last country picked in an import, else the country of the first linked account's number. */
function suggestedCountry(): { country: Country; source: string } | null {
  try {
    const iso = localStorage.getItem(COUNTRY_STORAGE_KEY);
    if (iso !== null) {
      const stored = COUNTRY_OPTIONS.find((c) => c.iso === iso);
      if (stored) return { country: stored, source: 'Last used' };
    }
  } catch {}
  for (const account of accounts()) {
    const digits = (account.phone_number || '').replace(/\D/g, '');
    const country = digits ? countryForNumber(digits) : null;
    if (country) return { country, source: `From account ${account.account_id}` };
  }
  return null;
}

const countryLabel = (c: Country) => (c.iso ? `${c.name} (+${c.dial})` : c.name);

/**
 * Match rank for a search query, lower is better, -1 for no match. Digits (with or without "+")
 * match calling codes by prefix; text matches the ISO code exactly or the name.
 */
function countryRank(c: Country, query: string): number {
  const q = query.trim().toLowerCase();
  if (!q) return 0;
  const digits = q.replace(/^\+\s*/, '');
  if (/^\d+$/.test(digits)) {
    if (!c.dial.startsWith(digits)) return -1;
    // Exact code first, then codes with fewer extra digits: "+6" lists +60…+66 before +670….
    return c.dial.length - digits.length;
  }
  const name = c.name.toLowerCase();
  if (c.iso.toLowerCase() === q) return 0;
  if (name.startsWith(q)) return 1;
  if (name.includes(` ${q}`)) return 2;
  return name.includes(q) ? 3 : -1;
}

/**
 * Searchable picker for the calling code applied to local numbers (`0812…`). Search matches the
 * country name, its ISO code or the digits of the calling code.
 */
export function CountryCodeSelect(props: {
  /** Calling code digits ("62"), or "" for none. */
  value: string;
  onChange: (dial: string) => void;
  /** How many rows start with a local 0; shown as a warning while no code is set. */
  localCount: number;
}) {
  const id = createUniqueId();
  const [selected, setSelected] = createSignal<Country>(
    COUNTRY_OPTIONS.find((c) => c.dial === props.value && c.dial !== '') ?? NO_COUNTRY
  );
  const [source, setSource] = createSignal('');

  const choose = (country: Country | null, origin = '') => {
    const next = country ?? NO_COUNTRY;
    setSelected(next);
    setSource(origin);
    props.onChange(next.dial);
  };

  onSettled(() => {
    if (props.value !== '') return;
    const suggestion = suggestedCountry();
    if (suggestion) choose(suggestion.country, suggestion.source);
  });

  // Kobalte's Combobox (2.0 alpha) loses its highlighted option on every arrow key under Solid 2,
  // so the listbox pattern is implemented here and Kobalte only positions the popup.
  const listId = createUniqueId();
  const inputId = createUniqueId();
  const [open, setOpen] = createSignal(false);
  /** Text typed since opening; null while the input shows the selected country. */
  const [query, setQuery] = createSignal<string | null>(null);
  const [active, setActive] = createSignal(0);
  let controlEl: HTMLDivElement | undefined;
  let inputEl: HTMLInputElement | undefined;
  let listEl: HTMLUListElement | undefined;

  /** Matches for the typed text, best rank first; every country when nothing is typed. */
  const matches = createMemo(() => {
    const q = query() ?? '';
    if (!q.trim()) return COUNTRY_OPTIONS;
    return COUNTRY_OPTIONS.map((c, i) => ({ c, i, rank: countryRank(c, q) }))
      .filter((r) => r.rank >= 0)
      .sort((a, b) => a.rank - b.rank || a.i - b.i)
      .map((r) => r.c);
  });
  const optionId = (c: Country) => `${listId}-${c.iso || 'none'}`;
  const activeOption = () => (open() ? matches()[active()] : undefined);

  const reveal = (index: number) => {
    const c = matches()[index];
    if (c) listEl?.querySelector(`[id="${optionId(c)}"]`)?.scrollIntoView({ block: 'nearest' });
  };
  const highlight = (index: number) => {
    const count = matches().length;
    if (count === 0) return;
    const next = Math.max(0, Math.min(count - 1, index));
    setActive(next);
    reveal(next);
  };
  const openList = () => {
    if (open()) return;
    setQuery(null);
    const index = Math.max(0, COUNTRY_OPTIONS.indexOf(selected()));
    setActive(index);
    setOpen(true);
    // The list renders on open; wait a frame before scrolling the selected country into view.
    requestAnimationFrame(() => reveal(index));
  };
  const closeList = () => {
    setOpen(false);
    setQuery(null);
  };
  const commit = (country: Country) => {
    choose(country);
    try {
      localStorage.setItem(COUNTRY_STORAGE_KEY, country.iso);
    } catch {}
    closeList();
  };

  const onKeyDown = (e: KeyboardEvent) => {
    switch (e.key) {
      case 'ArrowDown':
      case 'ArrowUp': {
        e.preventDefault();
        if (!open()) return openList();
        highlight(active() + (e.key === 'ArrowDown' ? 1 : -1));
        return;
      }
      case 'PageDown':
      case 'PageUp':
        if (!open()) return;
        e.preventDefault();
        highlight(active() + (e.key === 'PageDown' ? 8 : -8));
        return;
      case 'Enter': {
        const c = activeOption();
        if (!c) return;
        e.preventDefault();
        commit(c);
        return;
      }
      case 'Tab':
        closeList();
    }
  };

  const isInControl = (target: EventTarget | null) =>
    target instanceof Node && !!controlEl?.contains(target);

  return (
    <div>
      <label for={inputId} class={FIELD_LABEL_CLASS}>
        Default country code
      </label>
      <Popover
        open={open()}
        onOpenChange={(next) => (next ? openList() : closeList())}
        anchorRef={() => controlEl}
        placement="bottom-start"
        gutter={4}
        sameWidth
        fitViewport
      >
        <div
          ref={controlEl}
          class="flex items-center h-8 bg-[#111b21] border border-[#2a3942] rounded-lg focus-within:border-[#00a884] focus-within:ring-2 focus-within:ring-[#00a884]/40"
        >
          <Search size={13} class="ml-2.5 shrink-0 text-[#8696a0]" />
          <input
            ref={inputEl}
            id={inputId}
            type="text"
            role="combobox"
            autocomplete="off"
            spellcheck={false}
            aria-autocomplete="list"
            aria-expanded={open() ? 'true' : 'false'}
            aria-controls={listId}
            aria-activedescendant={activeOption() ? optionId(activeOption()!) : undefined}
            aria-describedby={`${id}-hint`}
            placeholder="Search country or code"
            class="flex-1 min-w-0 h-full bg-transparent! px-2! text-xs! text-[#e9edef] placeholder-[#8696a0] outline-none border-none!"
            value={query() ?? countryLabel(selected())}
            onInput={(e) => {
              setQuery(e.currentTarget.value);
              setActive(0);
              setOpen(true);
              listEl?.scrollTo({ top: 0 });
            }}
            onKeyDown={onKeyDown}
            onClick={(e) => {
              // Typing right after opening replaces the shown country instead of appending to it.
              if (query() === null) e.currentTarget.select();
              openList();
            }}
          />
          <button
            type="button"
            tabindex={-1}
            aria-label={open() ? 'Hide countries' : 'Show countries'}
            class="h-full w-8! flex-none! flex items-center justify-center text-[#8696a0] hover:text-[#e9edef] bg-transparent! border-none! p-0! rounded-none! cursor-pointer"
            onClick={() => {
              if (open()) closeList();
              else openList();
              inputEl?.focus();
            }}
          >
            <ChevronDown size={14} />
          </button>
        </div>
        <Popover.Portal>
          <Popover.Content
            class="bg-[#182229] border border-[#2a3942] rounded-xl shadow-dropdown p-1.5 z-[100] animate-popover outline-none"
            onOpenAutoFocus={(e) => e.preventDefault()}
            onCloseAutoFocus={(e) => e.preventDefault()}
            onInteractOutside={(e) => {
              if (isInControl(e.target)) e.preventDefault();
            }}
          >
            <Show
              when={matches().length > 0}
              fallback={
                <p class="px-2.5 py-2 text-xs text-[#8696a0] m-0">No country matches "{query()}"</p>
              }
            >
              <ul
                ref={listEl}
                id={listId}
                role="listbox"
                aria-label="Countries"
                class="max-h-64 overflow-y-auto space-y-0.5 m-0 p-0 list-none"
              >
                <For each={matches()}>
                  {(c, i) => (
                    <li
                      id={optionId(c)}
                      role="option"
                      aria-selected={c === selected() ? 'true' : 'false'}
                      data-active={i() === active() ? '' : undefined}
                      class="px-2.5 py-2 text-xs rounded-lg cursor-pointer flex items-baseline gap-2.5 text-[#e9edef] data-[active]:bg-[#202c33]"
                      // Keep focus in the input so typing continues to filter.
                      onMouseDown={(e) => e.preventDefault()}
                      onMouseMove={() => setActive(i())}
                      onClick={() => commit(c)}
                    >
                      <span class="w-7 shrink-0 text-[10px] font-semibold text-[#8696a0] tabular-nums">
                        {c.iso || '-'}
                      </span>
                      <span class="flex-1 truncate">{c.name}</span>
                      <Show when={c.dial}>
                        <span class="font-mono text-[11px] text-[#8696a0]">+{c.dial}</span>
                      </Show>
                      <span class="w-[13px] shrink-0 self-center">
                        <Show when={c === selected()}>
                          <Check size={13} class="text-[#00a884]" />
                        </Show>
                      </span>
                    </li>
                  )}
                </For>
              </ul>
            </Show>
          </Popover.Content>
        </Popover.Portal>
      </Popover>
      <Show
        when={props.value === '' && props.localCount > 0}
        fallback={
          <p id={`${id}-hint`} class={HINT_CLASS}>
            {/* Where the preselected country came from; nothing to explain for "No default code". */}
            <Show when={source() && selected().iso}>
              <span class="text-[#aebac1]">{source()}. </span>
            </Show>
            Applied to local numbers that start with 0. Numbers with + or 00 are kept as they are.
          </p>
        }
      >
        <p id={`${id}-hint`} role="status" class={`${HINT_CLASS} text-[#ffbc38]!`}>
          {props.localCount} number{props.localCount === 1 ? '' : 's'} start
          {props.localCount === 1 ? 's' : ''} with 0 and will be skipped unless you pick a country.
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
