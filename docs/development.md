# Development

## Build from source

Requirements: **Rust 1.88+ (2024 edition)**, **Node.js 20+**, and **pnpm 9+**.

```bash
# 1. Clone repository
git clone https://github.com/Akin01/wasche.git
cd wasche

# 2. Build web dashboard frontend
cd dashboard
pnpm install
pnpm build
cd ..

# 3. Compile release binary
cargo build --release

# 4. Run Wasche daemon
./target/release/wasche
```

The web dashboard will be available at **`http://127.0.0.1:3030`**.

## Demo data (fixtures)

`tests/fixtures/` holds a dummy dataset used by `tests/fixtures_test.rs` and for trying the dashboard:

| File | Contents |
| :--- | :--- |
| `contacts.csv` | 18 contacts in US, UK and Australian formats (`+`, `00`, bare international, local `07700 …`), a `Group` column, a quoted name with a comma, a duplicate, and three bad rows (blank, letters, too short). |
| `contacts.xlsx` | The same rows as a workbook, with digit-only phone numbers stored as Excel numbers. Regenerate with `node scripts/generate-fixtures.js`. |
| `campaign-recipients.csv` | Campaign targets with `Invoice No`, `Amount Due`, `Discount` and `Due Date` columns (template variables `{invoice_no}` and so on) and two bad rows. |

Every number is from a range reserved for fiction (US 202-555-01xx, UK 07700 900xxx, AU 0491 570 xxx). To load the dataset into a throwaway daemon (contacts grouped by their `Group` column, plus one draft campaign that is never started):

```bash
WASCHE_DATA_DIR=/tmp/wasche-demo WASCHE_WEB_PORT=3047 ./target/release/wasche &
node scripts/seed-demo.js http://127.0.0.1:3047
```

Pick United Kingdom (`+44`) as the default country code when importing these files through the dashboard so the local `07700 …` numbers resolve.
