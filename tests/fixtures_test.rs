//! Keeps the dummy dataset in tests/fixtures (also loaded by scripts/seed-demo.js) in step with
//! the spreadsheet parser, the phone normalizer and the contact/recipient importers.

use std::collections::BTreeSet;
use std::path::PathBuf;

use wasche::archive::{Archive, ContactImportOptions};
use wasche::import::{self, ColumnOverrides, ParsedSheet};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join(name)
}

fn parse(name: &str) -> ParsedSheet {
    import::parse_file(&fixture(name), ColumnOverrides::default()).unwrap()
}

#[test]
fn contacts_csv_and_xlsx_parse_to_the_same_rows() {
    let csv = parse("contacts.csv");
    let xlsx = parse("contacts.xlsx");

    assert_eq!(csv.phone_column, "phone_number");
    assert_eq!(csv.name_column.as_deref(), Some("full_name"));
    assert_eq!(csv.rows.len(), 18);
    assert_eq!(csv.rows[2].name.as_deref(), Some("Hart, Quinn"));
    assert_eq!(csv.rows[2].custom_fields["company"], "Hart & Sons, LLC");
    assert_eq!(csv.rows[0].custom_fields["group"], "VIP Clients");

    // The workbook stores digit-only phones as numbers; they must come back as plain digits.
    assert_eq!(xlsx.rows[2].phone, "12025550103");
    assert_eq!(xlsx.contact_entries(), csv.contact_entries());
}

#[test]
fn contacts_import_reports_bad_rows_and_dedupes() {
    let archive = Archive::in_memory().unwrap();
    let entries = parse("contacts.csv").contact_entries();

    let result = archive
        .import_contacts(
            &entries,
            &ContactImportOptions {
                default_country_code: Some("44".to_string()),
                new_group_name: Some("Fixture Import".to_string()),
                ..Default::default()
            },
            1_000,
        )
        .unwrap();

    // Blank phone, letters, and a 7-digit number are rejected; nothing else.
    let invalid_rows: Vec<usize> = result.invalid.iter().map(|i| i.row).collect();
    assert_eq!(invalid_rows, vec![13, 14, 15]);
    // 15 valid rows, one of which repeats Alice Morgan's number in another format.
    let group = result.group.unwrap();
    assert_eq!(group.member_count, 14);
    assert_eq!(archive.get_contacts_count(None, None, None).unwrap(), 14);

    // Local UK numbers resolve with the default country code; 00 and bare international work too.
    for phone in ["+447700900002", "+12025550104", "+61491570157"] {
        assert!(archive.get_contact(phone).unwrap().is_some(), "{phone}");
    }
}

#[test]
fn contacts_import_without_country_code_rejects_local_numbers() {
    let archive = Archive::in_memory().unwrap();
    let entries = parse("contacts.csv").contact_entries();
    let result = archive
        .import_contacts(&entries, &ContactImportOptions::default(), 1_000)
        .unwrap();
    let invalid_rows: Vec<usize> = result.invalid.iter().map(|i| i.row).collect();
    // Freddie Shaw and Grace Patel (07700 ...) join the three always-invalid rows.
    assert_eq!(invalid_rows, vec![5, 6, 13, 14, 15]);
}

#[test]
fn campaign_recipients_fixture_queues_with_template_variables() {
    let archive = Archive::in_memory().unwrap();
    archive
        .import_contacts(
            &parse("contacts.csv").contact_entries(),
            &ContactImportOptions {
                default_country_code: Some("44".to_string()),
                ..Default::default()
            },
            1_000,
        )
        .unwrap();

    let sheet = parse("campaign-recipients.csv");
    assert_eq!(sheet.phone_column, "phone");
    let keys: BTreeSet<&str> = sheet.rows[0]
        .custom_fields
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        keys,
        BTreeSet::from(["amount_due", "discount", "due_date", "invoice_no"])
    );

    let mut recipients = Vec::new();
    let mut rejected = Vec::new();
    for row in &sheet.rows {
        let fields = serde_json::Value::Object(row.custom_fields.clone()).to_string();
        match import::prepare_recipient(&row.phone, "", row.name.clone(), Some(fields), Some("44"))
        {
            Ok(r) => recipients.push(r),
            Err(_) => rejected.push(row.line),
        }
    }
    // Header is line 1: the blank phone (line 7) and "12345" (line 8) are rejected.
    assert_eq!(rejected, vec![7, 8]);

    let campaign_id = archive
        .create_campaign(
            "default",
            "Fixture campaign",
            "Hi {{name}}",
            None,
            25,
            90,
            None,
            1_000,
        )
        .unwrap();
    let outcome = archive.add_recipients(campaign_id, &recipients).unwrap();
    assert_eq!(outcome.added, 5);
    // Only Olivia Brooks is new to the archive; the rest came from contacts.csv.
    assert_eq!(outcome.seeded, 1);

    let alice = &recipients[0];
    let rendered = wasche::interpolate_template(
        "Hi {{name}}, invoice {{invoice_no}} for {{amount_due}} is due on {{Due Date}}; {discount} off.",
        alice.display_name.as_deref(),
        &alice.phone_number,
        &alice.jid,
        alice.custom_fields_json.as_deref(),
        wasche::TemplateSender::default(),
    );
    assert_eq!(
        rendered,
        "Hi Alice Morgan, invoice INV-2026-001 for 1250.00 is due on 2026-12-15; 10% off."
    );
}
