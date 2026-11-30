#!/usr/bin/env node
/**
 * Loads the dummy dataset in tests/fixtures into a running Wasche daemon over its REST API:
 * contacts grouped by their "Group" column, plus one draft campaign whose recipients come from
 * campaign-recipients.csv (extra columns become template variables).
 *
 * Every phone number is from a range reserved for fiction (US 202-555-01xx, UK 07700 900xxx,
 * AU 0491 570 xxx), and the campaign is created as a draft and never started. Point this at a
 * throwaway daemon (WASCHE_DATA_DIR=<temp dir> WASCHE_WEB_PORT=3047) rather than your real archive.
 *
 * Usage: node scripts/seed-demo.js <base_url> [sender_account_id]
 *   e.g. node scripts/seed-demo.js http://127.0.0.1:3047
 */

const path = require('path');
const { readCsvRecords } = require('./fixtures-csv');

const baseUrl = (process.argv[2] || '').replace(/\/+$/, '');
const senderAccount = process.argv[3] || 'default';
if (!/^https?:\/\//.test(baseUrl)) {
  console.error('Usage: node scripts/seed-demo.js <base_url> [sender_account_id]');
  console.error('Example: node scripts/seed-demo.js http://127.0.0.1:3047');
  process.exit(1);
}

const fixtures = path.resolve(__dirname, '..', 'tests', 'fixtures');
// UK trunk numbers (07700 ...) in the fixtures resolve with this default country code.
const DEFAULT_COUNTRY_CODE = '44';
const CAMPAIGN_NAME = 'Demo: November invoices';
const CAMPAIGN_TEMPLATE =
  'Hi {{name}}, invoice {{invoice_no}} for {{amount_due}} is due on {{due_date}}. ' +
  'Pay before then for {{discount}} off.';

/** Same header-key rule as the server and dashboard: "Invoice No" -> "invoice_no". */
const fieldKey = (header) =>
  header
    .trim()
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '_')
    .replace(/^_+|_+$/g, '');

async function api(method, route, body) {
  const res = await fetch(`${baseUrl}${route}`, {
    method,
    headers: body ? { 'Content-Type': 'application/json' } : undefined,
    body: body ? JSON.stringify(body) : undefined
  });
  const data = await res.json().catch(() => ({}));
  if (!res.ok || data.error) {
    throw new Error(`${method} ${route} -> ${res.status}: ${data.error || JSON.stringify(data)}`);
  }
  return data;
}

function reportInvalid(invalid, rows, phoneOf) {
  for (const entry of invalid || []) {
    const row = rows[entry.row];
    console.log(`    skipped "${phoneOf(row) || '(blank)'}": ${entry.reason}`);
  }
}

async function seedContacts() {
  const rows = readCsvRecords(path.join(fixtures, 'contacts.csv'));
  const { groups = [] } = await api('GET', '/api/contact-groups');
  const byGroup = new Map();
  for (const row of rows) {
    const name = row['Group'].trim();
    if (!byGroup.has(name)) byGroup.set(name, []);
    byGroup.get(name).push(row);
  }

  console.log(`Contacts from contacts.csv (${rows.length} rows):`);
  for (const [groupName, groupRows] of byGroup) {
    const existing = groups.find((g) => g.name.toLowerCase() === groupName.toLowerCase());
    const target = !groupName
      ? {}
      : existing
        ? { group_id: existing.id }
        : { new_group_name: groupName };
    const result = await api('POST', '/api/contacts/import', {
      contacts: groupRows.map((r) => ({ phone_number: r['Phone Number'], name: r['Full Name'] })),
      default_country_code: DEFAULT_COUNTRY_CODE,
      ...target
    });
    console.log(`  ${groupName || '(no group)'}: imported ${result.imported} of ${groupRows.length}`);
    reportInvalid(result.invalid, groupRows, (r) => r['Phone Number']);
  }
}

async function seedCampaign() {
  const rows = readCsvRecords(path.join(fixtures, 'campaign-recipients.csv'));
  const campaign = await api('POST', '/api/campaigns', {
    name: CAMPAIGN_NAME,
    template: CAMPAIGN_TEMPLATE,
    account_id: senderAccount,
    recipients: []
  });
  const id = campaign.campaign_id ?? campaign.id;
  const recipients = rows.map((r) => {
    const custom_fields = {};
    for (const [header, value] of Object.entries(r)) {
      if (header !== 'Phone' && header !== 'Name') custom_fields[fieldKey(header)] = value;
    }
    return { phone_number: r['Phone'], display_name: r['Name'] || undefined, custom_fields };
  });
  const result = await api('POST', `/api/campaigns/${id}/recipients`, {
    recipients,
    default_country_code: DEFAULT_COUNTRY_CODE
  });
  console.log(
    `Draft campaign #${id} "${CAMPAIGN_NAME}" (sender "${senderAccount}"): ` +
      `queued ${result.added} of ${rows.length}, ${result.seeded} new contact(s) saved`
  );
  reportInvalid(result.invalid, rows, (r) => r['Phone']);
}

(async () => {
  console.log(`Seeding demo data into ${baseUrl}\n`);
  await seedContacts();
  console.log();
  await seedCampaign();
})().catch((e) => {
  console.error(`Seeding failed: ${e.message}`);
  process.exit(1);
});
