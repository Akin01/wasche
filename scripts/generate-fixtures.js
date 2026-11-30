#!/usr/bin/env node
/**
 * Regenerates tests/fixtures/contacts.xlsx from tests/fixtures/contacts.csv.
 * Digit-only phone cells are written as Excel numbers, the case that used to come back
 * as scientific notation, so the workbook exercises numeric-cell handling.
 * Usage: node scripts/generate-fixtures.js   (needs `pnpm install` in dashboard/ for SheetJS)
 */

const path = require('path');
const { createRequire } = require('module');
const { parseCsv } = require('./fixtures-csv');
const fs = require('fs');

const root = path.resolve(__dirname, '..');
const XLSX = createRequire(path.join(root, 'dashboard', 'package.json'))('xlsx');

const csvPath = path.join(root, 'tests', 'fixtures', 'contacts.csv');
const xlsxPath = path.join(root, 'tests', 'fixtures', 'contacts.xlsx');

const [headers, ...rows] = parseCsv(fs.readFileSync(csvPath, 'utf8'));
const phoneIdx = headers.indexOf('Phone Number');
const table = [
  headers,
  ...rows.map((cells) =>
    cells.map((cell, i) => (i === phoneIdx && /^\d{8,15}$/.test(cell) ? Number(cell) : cell))
  )
];

const sheet = XLSX.utils.aoa_to_sheet(table);
const book = XLSX.utils.book_new();
XLSX.utils.book_append_sheet(book, sheet, 'Contacts');
XLSX.writeFile(book, xlsxPath, { compression: true });
console.log(`Wrote ${path.relative(root, xlsxPath)} (${rows.length} rows)`);
