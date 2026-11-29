//! Spreadsheet (.csv / .xlsx / .xls) parsing for contact and campaign recipient imports.

use anyhow::{Context, Result, anyhow};
use calamine::{Data, Reader};
use std::io::Read;
use std::path::Path;

use crate::archive::{ContactImportEntry, NewRecipient};
use crate::pacing::normalize_field_key;

/// Header names (after [`normalize_field_key`]) recognized as the phone column, by priority.
const PHONE_HEADERS: &[&str] = &[
    "phone",
    "phone_number",
    "phonenumber",
    "phone_no",
    "mobile",
    "mobile_number",
    "mobile_phone",
    "cell",
    "cell_phone",
    "cellphone",
    "whatsapp",
    "whatsapp_number",
    "wa",
    "wa_number",
    "msisdn",
    "number",
    "tel",
    "telephone",
    "telp",
    "hp",
    "no_hp",
    "nomor",
    "nomor_hp",
    "nomor_telepon",
    "contact_number",
];

/// Header names recognized as the contact name column, by priority.
const NAME_HEADERS: &[&str] = &[
    "name",
    "full_name",
    "fullname",
    "display_name",
    "contact_name",
    "customer_name",
    "nama",
    "nama_lengkap",
    "first_name",
];

/// One data row of an imported sheet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportedRow {
    /// 1-based row number in the source sheet (the header is row 1).
    pub line: usize,
    /// Raw phone cell text (not yet normalized).
    pub phone: String,
    /// Name cell text, if a name column exists and the cell is not blank.
    pub name: Option<String>,
    /// Every other column, keyed by its normalized header (blank cells become "").
    pub custom_fields: serde_json::Map<String, serde_json::Value>,
}

/// A parsed sheet with its detected column mapping.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedSheet {
    /// Normalized header names, in column order.
    pub headers: Vec<String>,
    pub phone_column: String,
    pub name_column: Option<String>,
    pub rows: Vec<ImportedRow>,
}

impl ParsedSheet {
    /// Rows as contact import entries (custom fields dropped).
    pub fn contact_entries(&self) -> Vec<ContactImportEntry> {
        self.rows
            .iter()
            .map(|row| ContactImportEntry {
                phone_number: row.phone.clone(),
                name: row.name.clone(),
            })
            .collect()
    }
}

/// Explicit column choices; `None` auto-detects. Names are matched after header normalization.
#[derive(Clone, Copy, Debug, Default)]
pub struct ColumnOverrides<'a> {
    pub phone_column: Option<&'a str>,
    pub name_column: Option<&'a str>,
}

/// Parses a `.csv`, `.xlsx`, `.xlsm` or `.xls` file (first worksheet for workbooks).
pub fn parse_file(path: &Path, columns: ColumnOverrides<'_>) -> Result<ParsedSheet> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let table = match ext.as_str() {
        "csv" | "txt" => {
            let file = std::fs::File::open(path)
                .with_context(|| format!("Cannot open '{}'", path.display()))?;
            read_csv_table(file)?
        }
        "xlsx" | "xlsm" | "xls" | "xlsb" | "ods" => read_workbook_table(path)?,
        _ => {
            return Err(anyhow!(
                "Unsupported file type '{}': expected .csv, .xlsx or .xls",
                path.display()
            ));
        }
    };
    parse_table(table, columns)
}

/// Parses CSV text (comma, semicolon or tab separated; UTF-8 with optional BOM).
pub fn parse_csv<R: Read>(reader: R, columns: ColumnOverrides<'_>) -> Result<ParsedSheet> {
    parse_table(read_csv_table(reader)?, columns)
}

fn read_csv_table<R: Read>(mut reader: R) -> Result<Vec<Vec<String>>> {
    let mut bytes = Vec::new();
    reader.read_to_end(&mut bytes)?;
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);

    let mut csv_reader = csv::ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .delimiter(sniff_delimiter(bytes))
        .from_reader(bytes);
    let mut table = Vec::new();
    for record in csv_reader.byte_records() {
        let record = record.context("Malformed CSV")?;
        table.push(
            record
                .iter()
                .map(|field| String::from_utf8_lossy(field).trim().to_string())
                .collect(),
        );
    }
    Ok(table)
}

/// Picks the most frequent of `,` `;` `\t` on the first line, ignoring quoted text.
fn sniff_delimiter(bytes: &[u8]) -> u8 {
    let mut counts = [(b',', 0usize), (b';', 0), (b'\t', 0)];
    let mut in_quotes = false;
    for &b in bytes {
        match b {
            b'"' => in_quotes = !in_quotes,
            b'\n' | b'\r' if !in_quotes => break,
            _ if !in_quotes => {
                if let Some(entry) = counts.iter_mut().find(|(d, _)| *d == b) {
                    entry.1 += 1;
                }
            }
            _ => {}
        }
    }
    counts
        .iter()
        .max_by_key(|(_, n)| *n)
        .filter(|(_, n)| *n > 0)
        .map_or(b',', |(d, _)| *d)
}

fn read_workbook_table(path: &Path) -> Result<Vec<Vec<String>>> {
    let mut workbook = calamine::open_workbook_auto(path)
        .with_context(|| format!("Cannot open workbook '{}'", path.display()))?;
    let range = workbook
        .worksheet_range_at(0)
        .ok_or_else(|| anyhow!("Workbook '{}' has no worksheets", path.display()))?
        .with_context(|| format!("Cannot read the first worksheet of '{}'", path.display()))?;
    Ok(range
        .rows()
        .map(|row| row.iter().map(cell_to_string).collect())
        .collect())
}

/// Renders a spreadsheet cell as text. Whole numbers print as plain digits so phone numbers
/// stored as numbers never become `6.28123456789e11` or `628123456789.0`.
pub fn cell_to_string(cell: &Data) -> String {
    match cell {
        Data::Int(i) => i.to_string(),
        Data::Float(f) => format_number(*f),
        Data::String(s) => s.trim().to_string(),
        Data::Bool(b) => b.to_string(),
        Data::DateTime(dt) if dt.is_datetime() => {
            let (year, month, day, hour, minute, second, _) = dt.to_ymd_hms_milli();
            if (hour, minute, second) == (0, 0, 0) {
                format!("{year:04}-{month:02}-{day:02}")
            } else {
                format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}")
            }
        }
        Data::DateTime(dt) => format_number(dt.as_f64()),
        Data::DateTimeIso(s) | Data::DurationIso(s) => s.clone(),
        Data::Error(_) | Data::Empty => String::new(),
    }
}

fn format_number(f: f64) -> String {
    if f.is_finite() && f.fract() == 0.0 && f.abs() < 1e15 {
        format!("{}", f as i64)
    } else {
        f.to_string()
    }
}

/// Maps a raw table (first non-blank row = headers) to phone, name, and custom-field columns.
///
/// When no header names a phone column and no override is given, a first row whose cells
/// look like phone numbers is treated as data and columns are named `column_1`, `column_2`, ….
pub fn parse_table(table: Vec<Vec<String>>, columns: ColumnOverrides<'_>) -> Result<ParsedSheet> {
    let mut rows = table
        .into_iter()
        .enumerate()
        .filter(|(_, cells)| cells.iter().any(|c| !c.trim().is_empty()));
    let Some((header_index, header_cells)) = rows.next() else {
        return Err(anyhow!("The file has no rows"));
    };

    let mut headers = unique_headers(&header_cells);
    let mut data: Vec<(usize, Vec<String>)> = Vec::new();
    let mut phone_idx = match columns.phone_column {
        Some(wanted) => Some(find_column(&headers, wanted).ok_or_else(|| {
            anyhow!(
                "Phone column '{}' not found. Available columns: {}",
                wanted,
                headers.join(", ")
            )
        })?),
        None => detect_column(&headers, PHONE_HEADERS, &["phone", "whatsapp", "mobile"]),
    };
    if phone_idx.is_none() {
        // Headerless sheet: the first row is already data.
        if let Some(idx) = header_cells.iter().position(|c| looks_like_phone(c)) {
            headers = (1..=header_cells.len())
                .map(|n| format!("column_{n}"))
                .collect();
            phone_idx = Some(idx);
            data.push((header_index, header_cells));
        }
    }
    let phone_idx = phone_idx.ok_or_else(|| {
        anyhow!(
            "Could not detect a phone number column; pass the column name explicitly. Available columns: {}",
            headers.join(", ")
        )
    })?;
    let name_idx = match columns.name_column {
        Some(wanted) => Some(find_column(&headers, wanted).ok_or_else(|| {
            anyhow!(
                "Name column '{}' not found. Available columns: {}",
                wanted,
                headers.join(", ")
            )
        })?),
        None => detect_column(&headers, NAME_HEADERS, &[]),
    }
    .filter(|idx| *idx != phone_idx);

    data.extend(rows);
    let rows = data
        .into_iter()
        .map(|(index, cells)| {
            let cell = |idx: usize| cells.get(idx).map(|c| c.trim()).unwrap_or_default();
            let custom_fields = headers
                .iter()
                .enumerate()
                .filter(|(idx, _)| *idx != phone_idx && Some(*idx) != name_idx)
                .map(|(idx, key)| (key.clone(), serde_json::Value::from(cell(idx))))
                .collect();
            ImportedRow {
                line: index + 1,
                phone: cell(phone_idx).to_string(),
                name: name_idx
                    .map(cell)
                    .filter(|n| !n.is_empty())
                    .map(ToString::to_string),
                custom_fields,
            }
        })
        .collect();

    Ok(ParsedSheet {
        phone_column: headers[phone_idx].clone(),
        name_column: name_idx.map(|idx| headers[idx].clone()),
        headers,
        rows,
    })
}

/// Normalizes headers; blank ones become `column_N` and repeats get `_2`, `_3`, … suffixes.
fn unique_headers(cells: &[String]) -> Vec<String> {
    let mut headers: Vec<String> = Vec::with_capacity(cells.len());
    for (idx, cell) in cells.iter().enumerate() {
        let base = match normalize_field_key(cell) {
            key if key.is_empty() => format!("column_{}", idx + 1),
            key => key,
        };
        let mut key = base.clone();
        let mut n = 2;
        while headers.contains(&key) {
            key = format!("{base}_{n}");
            n += 1;
        }
        headers.push(key);
    }
    headers
}

fn find_column(headers: &[String], wanted: &str) -> Option<usize> {
    let key = normalize_field_key(wanted);
    headers.iter().position(|h| *h == key)
}

fn detect_column(headers: &[String], exact: &[&str], contains: &[&str]) -> Option<usize> {
    exact
        .iter()
        .find_map(|alias| headers.iter().position(|h| h == alias))
        .or_else(|| {
            headers
                .iter()
                .position(|h| contains.iter().any(|needle| h.contains(needle)))
        })
}

fn looks_like_phone(cell: &str) -> bool {
    let cell = cell.trim();
    let digits = cell.chars().filter(char::is_ascii_digit).count();
    digits >= 7
        && cell
            .chars()
            .all(|c| c.is_ascii_digit() || " +-().".contains(c))
}

/// Builds a campaign recipient from request parts. A phone number is normalized (with the
/// optional default country code); a JID alone is accepted as-is. Returns the rejection
/// reason when neither yields a usable target.
pub fn prepare_recipient(
    phone_number: &str,
    jid: &str,
    display_name: Option<String>,
    custom_fields_json: Option<String>,
    default_country_code: Option<&str>,
) -> std::result::Result<NewRecipient, String> {
    let phone_number = phone_number.trim();
    let jid = jid.trim();
    let (jid, phone_number) = if !phone_number.is_empty() {
        match crate::pacing::normalize_phone_number_with_default(phone_number, default_country_code)
        {
            Some((e164, normalized_jid)) if jid.is_empty() => (normalized_jid, e164),
            Some((e164, _)) => (jid.to_string(), e164),
            None if jid.is_empty() => {
                return Err(crate::pacing::invalid_phone_reason(
                    phone_number,
                    default_country_code,
                ));
            }
            None => (jid.to_string(), phone_number.to_string()),
        }
    } else if !jid.is_empty() {
        let phone = crate::pacing::normalize_phone_number(jid)
            .filter(|_| jid.ends_with("@s.whatsapp.net"))
            .map(|(e164, _)| e164)
            .unwrap_or_default();
        (jid.to_string(), phone)
    } else {
        return Err("Missing phone_number or jid".to_string());
    };
    Ok(NewRecipient {
        jid,
        phone_number,
        display_name: display_name
            .map(|n| n.trim().to_string())
            .filter(|n| !n.is_empty()),
        custom_fields_json,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> ParsedSheet {
        parse_csv(text.as_bytes(), ColumnOverrides::default()).unwrap()
    }

    #[test]
    fn test_csv_with_extra_columns_and_quoted_field() {
        let sheet = parse(
            "\u{feff}Name,Phone Number,Invoice No.,Due-Date,Company\r\n\
             \"Doe, Jane\",+1 (415) 555-2671,INV-001,2026-12-01,\"ACME \"\"West\"\"\"\r\n\
             Budi,0812-3456-789,INV-002,,Toko Budi\r\n\
             ,,,,\r\n",
        );
        assert_eq!(
            sheet.headers,
            vec!["name", "phone_number", "invoice_no", "due_date", "company"]
        );
        assert_eq!(sheet.phone_column, "phone_number");
        assert_eq!(sheet.name_column.as_deref(), Some("name"));
        assert_eq!(sheet.rows.len(), 2);

        let jane = &sheet.rows[0];
        assert_eq!(jane.line, 2);
        assert_eq!(jane.name.as_deref(), Some("Doe, Jane"));
        assert_eq!(jane.phone, "+1 (415) 555-2671");
        assert_eq!(
            serde_json::Value::Object(jane.custom_fields.clone()),
            serde_json::json!({
                "invoice_no": "INV-001",
                "due_date": "2026-12-01",
                "company": "ACME \"West\"",
            })
        );
        assert_eq!(sheet.rows[1].custom_fields["due_date"], "");
        assert_eq!(sheet.contact_entries()[1].phone_number, "0812-3456-789");
    }

    #[test]
    fn test_semicolon_csv_overrides_and_duplicate_headers() {
        let text = "Customer;Cell;Cell;Notes\nAli;628111;628222333444;x\n";
        let sheet = parse_csv(
            text.as_bytes(),
            ColumnOverrides {
                phone_column: Some("Cell 2"),
                name_column: Some("customer"),
            },
        )
        .unwrap();
        assert_eq!(sheet.headers, vec!["customer", "cell", "cell_2", "notes"]);
        assert_eq!(sheet.rows[0].phone, "628222333444");
        assert_eq!(sheet.rows[0].name.as_deref(), Some("Ali"));
        assert_eq!(
            sheet.rows[0].custom_fields.keys().collect::<Vec<_>>(),
            vec!["cell", "notes"]
        );

        let missing = parse_csv(
            text.as_bytes(),
            ColumnOverrides {
                phone_column: Some("msisdn"),
                name_column: None,
            },
        )
        .unwrap_err();
        assert!(
            missing
                .to_string()
                .contains("Phone column 'msisdn' not found")
        );
    }

    #[test]
    fn test_auto_detects_aliases_and_headerless_lists() {
        let sheet = parse("first_name\tWhatsApp\n Ana \t+628123456789\n");
        assert_eq!(sheet.phone_column, "whatsapp");
        assert_eq!(sheet.name_column.as_deref(), Some("first_name"));
        assert_eq!(sheet.rows[0].name.as_deref(), Some("Ana"));

        let sheet = parse("Customer Mobile Phone,Label\n628123456789,a\n");
        assert_eq!(sheet.phone_column, "customer_mobile_phone");
        assert_eq!(sheet.name_column, None);

        let headerless = parse("+628123456789,Budi\n447911123456,Olivia\n");
        assert_eq!(headerless.headers, vec!["column_1", "column_2"]);
        assert_eq!(headerless.rows.len(), 2);
        assert_eq!(headerless.rows[0].line, 1);
        assert_eq!(headerless.rows[1].phone, "447911123456");

        let err = parse_csv("a,b\n1,2\n".as_bytes(), ColumnOverrides::default()).unwrap_err();
        assert!(
            err.to_string()
                .contains("Could not detect a phone number column")
        );
    }

    #[test]
    fn test_excel_numbers_render_as_plain_digits() {
        assert_eq!(cell_to_string(&Data::Float(628123456789.0)), "628123456789");
        assert_eq!(
            cell_to_string(&Data::Float(6.28123456789e11)),
            "628123456789"
        );
        assert_eq!(cell_to_string(&Data::Int(447911123456)), "447911123456");
        assert_eq!(cell_to_string(&Data::Float(12.5)), "12.5");
        assert_eq!(cell_to_string(&Data::String(" x ".into())), "x");
        assert_eq!(cell_to_string(&Data::Empty), "");
    }

    #[test]
    fn test_xlsx_file_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("leads.xlsx");
        let mut workbook = rust_xlsxwriter::Workbook::new();
        let sheet = workbook.add_worksheet();
        sheet.write_string(0, 0, "Phone").unwrap();
        sheet.write_string(0, 1, "Full Name").unwrap();
        sheet.write_string(0, 2, "Discount").unwrap();
        sheet.write_number(1, 0, 628123456789.0).unwrap();
        sheet.write_string(1, 1, "Budi").unwrap();
        sheet.write_number(1, 2, 15.0).unwrap();
        sheet.write_string(2, 0, "+1 415 555 2671").unwrap();
        workbook.save(&path).unwrap();

        let parsed = parse_file(&path, ColumnOverrides::default()).unwrap();
        assert_eq!(parsed.phone_column, "phone");
        assert_eq!(parsed.name_column.as_deref(), Some("full_name"));
        assert_eq!(parsed.rows[0].phone, "628123456789");
        assert_eq!(parsed.rows[0].custom_fields["discount"], "15");
        assert_eq!(parsed.rows[1].phone, "+1 415 555 2671");
        assert_eq!(parsed.rows[1].name, None);

        let unsupported = parse_file(&dir.path().join("x.pdf"), ColumnOverrides::default());
        assert!(unsupported.is_err());
    }

    #[test]
    fn test_prepare_recipient() {
        let r = prepare_recipient("0812 3456 789", "", Some(" Budi ".into()), None, Some("62"))
            .unwrap();
        assert_eq!(r.jid, "628123456789@s.whatsapp.net");
        assert_eq!(r.phone_number, "+628123456789");
        assert_eq!(r.display_name.as_deref(), Some("Budi"));

        let jid_only =
            prepare_recipient("", "447911123456@s.whatsapp.net", None, None, None).unwrap();
        assert_eq!(jid_only.phone_number, "+447911123456");

        assert_eq!(
            prepare_recipient("0812 3456 789", "", None, None, None).unwrap_err(),
            "Local number starting with 0 needs a default country code"
        );
        assert!(prepare_recipient("", "", None, None, None).is_err());
    }
}
