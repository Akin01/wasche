// Shared spreadsheet parsing for the contact and campaign recipient importers.
// SheetJS is loaded on demand so it stays out of the main bundle.

export const SPREADSHEET_ACCEPT =
  '.csv,.xlsx,.xls,text/csv,application/vnd.ms-excel,application/vnd.openxmlformats-officedocument.spreadsheetml.sheet';

export interface ParsedTable {
  headers: string[];
  rows: string[][];
  /** 1-based spreadsheet line number of each entry in `rows` */
  lineNumbers: number[];
}

const PHONE_HEADER_KEYS = [
  'phone',
  'phone_number',
  'phonenumber',
  'mobile',
  'mobile_number',
  'mobile_phone',
  'cell',
  'cellphone',
  'whatsapp',
  'whatsapp_number',
  'wa',
  'wa_number',
  'msisdn',
  'tel',
  'telephone',
  'hp',
  'no_hp',
  'nomor',
  'nomor_hp',
  'nomor_wa',
  'number',
  'contact_number'
];

const NAME_HEADER_KEYS = [
  'name',
  'full_name',
  'fullname',
  'contact_name',
  'display_name',
  'customer_name',
  'customer',
  'nama',
  'nama_lengkap',
  'first_name'
];

const PHONE_VALUE_RE = /^\+?[\d\s\-().]{7,20}$/;

/**
 * Normalizes a column header into a custom-field key. Must match the server rule:
 * trim, lowercase, every run of chars outside [a-z0-9] becomes one `_`, strip edge `_`.
 */
export function normalizeHeaderKey(header: string): string {
  return header
    .trim()
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '_')
    .replace(/^_+|_+$/g, '');
}

export function looksLikePhone(value: string): boolean {
  const v = value.trim();
  return PHONE_VALUE_RE.test(v) && v.replace(/\D/g, '').length >= 7;
}

/** Digits only, at most 3 (country codes are 1–999), e.g. "+62" → "62". */
export function sanitizeCountryCode(value: string): string {
  return value.replace(/\D/g, '').slice(0, 3);
}

/** Reads every cell of the first worksheet as display text (never scientific notation). */
export async function readSpreadsheetFile(file: File): Promise<string[][]> {
  // Dynamic import on purpose: code-splits SheetJS out of the main bundle until an import runs.
  const XLSX = await import('xlsx');
  const isCsv = /\.csv$/i.test(file.name) || file.type === 'text/csv';
  const workbook = isCsv
    ? XLSX.read((await file.text()).replace(/^\uFEFF/, ''), { type: 'string', raw: true })
    : XLSX.read(await file.arrayBuffer(), { type: 'array' });
  const sheetName = workbook.SheetNames[0];
  const sheet = sheetName ? workbook.Sheets[sheetName] : undefined;
  if (!sheet || !sheet['!ref']) return [];

  const range = XLSX.utils.decode_range(sheet['!ref']);
  const matrix: string[][] = [];
  for (let r = range.s.r; r <= range.e.r; r++) {
    const row: string[] = [];
    for (let c = range.s.c; c <= range.e.c; c++) {
      const cell = sheet[XLSX.utils.encode_cell({ r, c })];
      if (!cell || cell.v === undefined || cell.v === null) {
        row.push('');
        continue;
      }
      const formatted = cell.w ?? String(cell.v);
      // Long numeric phone cells are formatted as "6.28123E+12" by the General format.
      if (cell.t === 'n' && Number.isInteger(cell.v) && /e/i.test(formatted)) {
        row.push(String(cell.v));
      } else {
        row.push(formatted.trim());
      }
    }
    matrix.push(row);
  }
  return matrix;
}

/** Heuristic: a first row that already holds a phone number is data, not a header. */
export function firstRowLooksLikeHeader(matrix: string[][]): boolean {
  const first = matrix.find((row) => row.some((v) => v !== ''));
  if (!first) return true;
  return !first.some((v) => looksLikePhone(v));
}

export function buildTable(matrix: string[][], hasHeader: boolean): ParsedTable {
  const indexed = matrix
    .map((row, i) => ({ row, line: i + 1 }))
    .filter(({ row }) => row.some((v) => v !== ''));
  const width = indexed.reduce((max, { row }) => Math.max(max, row.length), 0);
  const headerRow = hasHeader ? (indexed.shift()?.row ?? []) : [];
  const headers = Array.from(
    { length: width },
    (_, i) => (headerRow[i] || '').trim() || `Column ${i + 1}`
  );
  return {
    headers,
    rows: indexed.map(({ row }) => Array.from({ length: width }, (_, i) => row[i] ?? '')),
    lineNumbers: indexed.map(({ line }) => line)
  };
}

function detectByHeader(headers: string[], keys: string[]): number {
  const normalized = headers.map(normalizeHeaderKey);
  for (const key of keys) {
    const idx = normalized.indexOf(key);
    if (idx !== -1) return idx;
  }
  for (const key of keys) {
    if (key.length < 4) continue;
    const idx = normalized.findIndex((h) => h.includes(key));
    if (idx !== -1) return idx;
  }
  return -1;
}

/** Index of the most likely phone column, or -1 when nothing fits. */
export function detectPhoneColumn(table: ParsedTable): number {
  const byHeader = detectByHeader(table.headers, PHONE_HEADER_KEYS);
  if (byHeader !== -1) return byHeader;
  const sample = table.rows.slice(0, 50);
  if (sample.length === 0) return -1;
  let best = -1;
  let bestScore = 0;
  for (let c = 0; c < table.headers.length; c++) {
    const score = sample.filter((row) => looksLikePhone(row[c] || '')).length / sample.length;
    if (score > bestScore) {
      best = c;
      bestScore = score;
    }
  }
  return bestScore >= 0.6 ? best : -1;
}

/** Index of the most likely name column (never the phone column), or -1. */
export function detectNameColumn(table: ParsedTable, phoneColumn: number): number {
  const idx = detectByHeader(table.headers, NAME_HEADER_KEYS);
  return idx === phoneColumn ? -1 : idx;
}

/**
 * Parses pasted numbers: one entry per line, optionally `phone, name` (comma, semicolon or tab).
 * Lines without a phone-looking first part are treated as several numbers separated by commas.
 */
export function parsePastedNumbers(text: string): Array<{ phone: string; name: string }> {
  const out: Array<{ phone: string; name: string }> = [];
  for (const line of text.split(/\r?\n/)) {
    const trimmed = line.trim();
    if (!trimmed) continue;
    const parts = trimmed
      .split(/[,;\t]/)
      .map((p) => p.trim())
      .filter(Boolean);
    if (parts.length === 2 && looksLikePhone(parts[0]) && !looksLikePhone(parts[1])) {
      out.push({ phone: parts[0], name: parts[1] });
    } else {
      for (const p of parts) out.push({ phone: p, name: '' });
    }
  }
  return out;
}

/** Builds `custom_fields` from every column except phone/name, keyed by normalized header. */
export function extraColumnKeys(
  table: ParsedTable,
  phoneColumn: number,
  nameColumn: number
): Array<{ index: number; key: string }> {
  const seen = new Set<string>();
  const out: Array<{ index: number; key: string }> = [];
  table.headers.forEach((header, index) => {
    if (index === phoneColumn || index === nameColumn) return;
    const key = normalizeHeaderKey(header);
    if (!key || seen.has(key)) return;
    seen.add(key);
    out.push({ index, key });
  });
  return out;
}
