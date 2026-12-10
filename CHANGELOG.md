# Changelog

All notable changes to Quarter Ingest are recorded here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project aims at [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## 0.3.12 (2026-12-09)

### Changed

- **MCP `read_file` returns the head line beside its records.** A new `head` object is the `read --schema-version` head line without its contract fields: a Xero ledger's `format`, each account's `opening`, `closing`, `closing_check`, `totals` and `says` (such as `opening not stated`), `one_sided` and `merged` rows, how entries were paired, how the currency was read, a bank file's `statements` and a bank CSV's `coverage`. One function builds it for both, and it is masked as records are. Before, an assistant got the rows with these warnings left out. Records, paging and `check_file` are unchanged, and the record contract (`quarter-files-read/1`), `schema_version` and `schema_sha256` do not move.

## 0.3.11 (2026-12-09)

### Added

- **Xero's General Ledger Detail reads as ledger lines, and Account Transactions reads its real export.** Summary rows (Opening Balance, `Total <account>`, Net movement, Closing Balance, the final Total) are structure, "No transactions within this period" is an account with no lines, and dates written as Excel day numbers read as dates. A formula is never a stated figure: a typed Total, Net movement or Closing Balance is checked against the lines (a disagreement refuses the file, naming the row), a formula one is "not stated" and not checked, and the head line says `computed`, `opening not stated` or `closing not stated` for each account. A transaction's two sides are paired by date, source and Related account, never by Reference alone, and lines whose other side is not in the file are listed in the head line as `one_sided` with their rows. Both formats name themselves (`format`) in the head line. The record contract (`quarter-files-read/1`), `schema_version` and `schema_sha256` do not move: the records are the existing `ledger_line` and `opening_balance_line`, and the additions are in the head line. Before, both Xero ledger exports were refused.

### Changed

- **Xero ledger readers, second round.** A transaction whose every side is in the file but does not balance is refused, naming its rows; one-sided is only for lines whose other side has no section or no line. Two same-day invoices are separate entries (grouped by Reference; entries that cannot be told apart are listed in the head line as `merged`), and a split payment with one stray line is one entry plus a one-sided stray. An account with no Opening Balance row is "opening not stated" and its closing is not checked. Related account names in the head are the account heading's own text. A formula in a line's Debit, Credit or Date, an account heading without a code, a General Ledger Detail Total whose SUM range contradicts the lines, and a line dated outside the title's period are refused; a report where every account has no transactions reads with no record; an .xlsx refusal says "file", not "CSV file". Header-only changes: the record contract, `schema_version` and `schema_sha256` do not move.

## 0.3.10 (2026-12-09)

### Added

- **The head line reports each statement's opening balance.** Each `statements` entry now carries `opening_minor`: the BAI2 type code 010 balance, or the camt.053 `OPBD` balance, in minor units. An OFX statement states none, so its entry says `null`. The readers already read it to check that the opening plus the entries equals the closing; now it is reported, so a program can chain daily or weekly statements by their balances. The record contract (`quarter-files-read/1`), `schema_version` and `schema_sha256` do not move: the field is in the head line, not in a record.

### Changed

- Cargo.lock: serde, serde_core and serde_derive move from 1.0.229, which was yanked, to 1.0.230. No code
  change; cargo-deny refused the yanked versions.

## 0.3.9 (2026-12-07)

### Added

- **quarter-ingest builds for WebAssembly (`wasm32-wasip1`).** The same `main`, the same arguments and the same output, for a web page to run with no upload. `scripts/wasm-parity.sh` runs `read --schema-version` and `check` on every fixture, books files `--as books`, and the QuickBooks ledger with its Account List, through the native binary and through the `.wasm` under Node's WASI, and fails on any difference in stdout, stderr or exit status: 192 cases the same. The one difference it allows is the number in an operating-system error (a missing file is os error 2 natively, 44 under WASI). The WebAssembly build carries the time zone database (`jiff-tzdb`), since it has no `/usr/share/zoneinfo`; without it every processor report was refused there. Native builds are unchanged: the file mode checks on the key file and the git work-tree check run only on Unix, as before. CI builds it and runs the parity check on every pull request, and a release attaches `quarter-ingest-VERSION-wasm32-wasip1.wasm`, checksummed and attested, only after the same check passes. Before, quarter-ingest built for macOS and Linux only.

### Security

- **serde_json 1.0.157**, for RUSTSEC-2026-0649 (deserializing a `RawValue` from a `Map` skipped JSON validation). Quarter Ingest never builds a `RawValue`, so no output changes; the dependency check fails on the advisory, so the lock moves.

## 0.3.8 (2026-12-06)

### Added

- **Each bank statement says the days it covers.** `read --schema-version` lists each statement with `coverage`: `from`, `through` and `source`, as the file states them: OFX `DTSTART` and `DTEND`, camt.053 `FrToDt` (null when the bank leaves it out, never guessed), and BAI2's as-of date in its 02 record (one day). A period that does not read is refused, naming it. So a statement whose lines stop before its end can be told from a quiet account. A bank CSV states no period: its coverage is its first and last line's days, said to be `from the lines`, and `--through DATE` states the last day it covers (refused when it is before the last line). Before, no statement said which days it covered.
- **A books file reads in the currency it names, or says it assumed USD.** A books file that names a currency other than USD (in a Currency column, in a header as `Amount (CAD)`, or in its title as "Amounts in CAD") is refused unless `--currency` says that currency: "the file names its currency as CAD, and Quarter reads books as USD unless told; read it with --currency CAD". A file that names two currencies is refused, and one that names a currency other than `--currency` is refused too. When the file names no currency and none is given, it still reads as USD, and says so: `check` gives `"currency": "amounts read as USD (the file names no currency)"`, and `read --schema-version` puts the same on its first line. `read` and `check` take `--currency` for books. Before, every books file was read as USD with nothing said, even one whose Currency column said CAD.
- **QuickBooks Online's current general ledger reads with its Account List.** The ledger QuickBooks Online exports today adds a Distribution account column and writes each Amount in its account's own sense (a bill is +300.00 under Accounts Payable, a credit, and +300.00 under the expense, a debit), so nothing in it says which side an account sits on. `read` and `check` take `--accounts FILE`, the Account List export (Reports, Account List, export as CSV), whose Type column gives each account's side by a written table (Bank, Accounts receivable (A/R), Other Current Assets, Fixed Assets, Other Assets, Cost of Goods Sold, Expenses and Other Expense are debits; Accounts payable (A/P), Credit Card, Other Current Liabilities, Long Term Liabilities, Equity, Income and Other Income are credits). A Type not in the table is refused, naming it; without the list the ledger is refused, naming the export to run. Each heading, which names an account by its last name only, is resolved to the Account List's full path among the headings still open, so two accounts with one last name under different parents stay apart; each row's Distribution account must be its heading's last name. Every "Total for X" must equal X's own rows, and every "Total for X with sub-accounts" all of them, or the file is refused naming the row. A blank Amount is never read as 0: an Inventory Adjust row with a blank Amount (an inventory quantity line, no money) is no line and is counted in a note, and any other row with a blank Amount is refused, naming its line; a line with an empty Split is grouped into its transaction like any other and is counted too. Lines come out debits positive, as every ledger's do. Before, the ledger was refused ("no account heads this row").
- **The QuickBooks Online Account List reads in its current layout** (`Account Name`, `Type`, `Detail type`, `Description`, `Total balance`), and its TOTAL row is checked against the Total balance column, so the two never silently differ. Before, the current Account List export was refused ("no header in its first 10 rows is a ... account list").
- **Xero's Account Transactions report reads as ledger lines.** Each line of each account (headed "090 - Checking Account") gives a `ledger_line`: `account` (the name, without its code), `day` (Xero writes dates as Excel day numbers in a date format, read by the workbook's own date system, 1900 or 1904; a bare day number with no date format is refused, since once the workbook is read as CSV its date system is gone and the number could be either of two days four years apart), `party` (the Contact), `amount_minor` (debits positive) and `line` (the Excel row). The report has no transaction type, so `transaction_type` is null. It has no transaction id either: two rows share an `entry` only when they pair exactly (the same day, Contact and Reference, opposite amounts, and each row's Related account naming the other row's account, with exactly one such partner each), and carry `entry_basis` `"paired"`. Every other row is its own entry with `entry_basis` `"single"`: a real line whose partner is unknown, not a complete entry. `check` counts both (`entries`) and notes that entries are paired from Related account; `read --schema-version` puts the same counts on its first line. An Opening Balance row is never a ledger line: it reads as an `opening_balance_line` (`account`, `balance_minor`, `as_of` the day before the period, `currency`, `line`). Each account's lines must add up to its Total row (a SUM over exactly its lines, or the one cell of its one line), its opening plus its lines must equal its stated Closing Balance, and the report's Total must name every account's Total row; otherwise the file is refused, naming the account. "No transactions within this period" rows are counted and skipped. Before, the report was not recognised.
- **A Xero US trial balance reads as records.** Xero's US trial balance names its day "As of December 31, 2026" and heads its amounts `Debit - Year to date` and `Credit - Year to date`, beside a comparison column for a past day. It now gives one `trial_balance_line` per account from the year-to-date columns; the comparison column is never read. Before, it was not recognised as a trial balance.
- **A payables aging summary reads as records.** A QuickBooks Online A/P Aging Summary (CSV) or a Xero Accounts Payable Aging Summary (.xlsx) gives one `payable_aging_line` per vendor row: `vendor`, `parent`, `buckets` (each age column as its header names it), `total_minor`, `as_of` and `currency`, with its row as `line`. It is its own record type, never `aging_line`, so a receivables check is never handed a payables file. A vendor's debit balance (a credit owed to us) stays negative on its own row and never offsets another. Every total row is checked as for receivables, including Xero's Aged Payables section, whose Total Aged Payables row must add its vendor rows and whose report Total names that row (`=B16`). `check` counts the lines. Before, both files were refused.

### Fixed

- **Excel's 1900-02-29 is refused.** In a workbook in the 1900 date system, a date cell holding day number 60 (Excel's 1900-02-29, a day that never was) read as 1900-03-01, the same day as 61. It is now refused, naming the cell.

### Changed

- **A trial balance's total row is checked.** Its debit and its credit must each equal the account rows' sum, or be a SUM formula over exactly those rows, as Xero writes it. A total row that disagrees with its own rows is refused, naming the row. Before, the total row was skipped unread. A trial balance with no total row still reads: its rows are added up, and `check` and each `trial_balance_line` say "no total row; totals checked by sum" (`notes`).
- **A trial balance whose debits and credits differ reads.** It is a finding about the books, not a broken file. `check` reports it as a problem ("debits exceed credits by 1.00 USD", or the other way), and every `trial_balance_line` carries `out_of_balance_minor` (debits less credits, 0 when they agree) so a tie-out can report it. Before, such a file was refused.

- **The two vendor demo-company aging exports are out of the repository.** 0.3.7 added a QuickBooks Online sample-company A/R Aging Summary and a Xero Demo Company Accounts Receivable Aging Summary to `fixtures/books/`; the vendors' terms for redistributing that data were not checked, so both are removed. In their place, `quickbooks-ar-aging-summary.csv` and `xero-ar-aging-summary.xlsx` keep every row, cell position and quirk of the real files (parent customers and their Total for rows, the report total, the run time, Xero's Percentage of total row and its `ca="1"` SUM formulas) with every name and every amount invented (none derived from the vendors' data), so each test still meets each trap. The real files are read only when `QUARTER_REAL_EXPORTS` names a folder holding them. The files remain in the history before this change.

## 0.3.7 (2026-12-06)

### Added

- **A receivables aging summary reads as records.** `read` gives a QuickBooks Online A/R Aging Summary (CSV) or a Xero Accounts Receivable Aging Summary (Excel) one `aging_line` per customer row: `customer`, `parent` (the parent customer a sub-customer is listed under, else `null`), `buckets` (each age column with the label its header gives and its `amount_minor`), `total_minor`, `as_of` and `currency`, with its row as `line`. `check` counts them. The file is refused, naming the row, when a customer row's columns do not add up to its Total, when a Total for row or the report's total does not equal the customer rows under it, or when a row is one Quarter does not know. A credit stays negative. The day comes from the report's title; a file without one is refused, and today is never assumed. Read on two real exports from public demo companies, now in `fixtures/books/`.
- **Behaviour change for every reader: a workbook formula marked to calculate on open is no longer read as its saved value.** In any .xlsx, a cell whose formula has `ca="1"` is now written as its formula, such as `=SUM(B7:B12)`, not as the value saved with it, whatever that value is. Before, such a cell read as its saved value: Xero saves its report totals this way with 0, so they read as 0. Now any reader that needs an amount in such a cell refuses the row, where it used to read 0 (or whatever was saved). This applies to every reader that takes a workbook (bank CSV, processor and seller exports, books, vendors), not only the aging summary. A text cell with such a formula shows the formula text. A formula without `ca="1"` still reads as its saved value, as before.

## 0.3.6 (2026-12-06)

### Added

- **A ledger line names who it was with.** A `ledger_line` carries `party`, the name on its entry's first row (a vendor, a customer), and `transaction_type`, the type as the export writes it (Expense, Bill Payment (Check), Credit Card Expense). Both are `null` where the export has none. Names are masked like every other name. Entry ids are unchanged.

## 0.3.5 (2026-12-06)

### Added

- **A trial balance reads as records.** `read` gives a QuickBooks or Xero trial balance export one `trial_balance_line` per account: `account`, `balance_minor` (debits positive, credits negative, as ledger lines are), `side` (`debit` or `credit`), `as_of` (the day in the report's title) and `currency`, with the row it came from as `line`. `check` counts those lines; before, a trial balance read as 0 records. A trial balance whose debits and credits differ is still refused.
- **Every ledger line cites its row.** A `ledger_line` from a general ledger, journal or transaction list carries `line`, the first row of the file that posts to its account in its entry (it was `null`). In a workbook that is the Excel row. The hashed entry id is unchanged, so held records keep their ids.

## 0.3.4 (2026-12-05)

### Added

- **Excel workbooks (.xlsx) read like the CSV they would save as.** Every command (check, read, clean and the MCP tools) reads an `.xlsx` through `readers::xlsx`: the one visible sheet becomes CSV row for row, so CSV line N is Excel row N and every record cites the row a person sees; shared and inline strings are text, a number keeps Excel's 15 significant digits, a number in a date format is an ISO date (1900 and 1904 date systems), TRUE and FALSE stay words. Then the usual readers read it, so a card export saved as .xlsx keeps its direction from the `Type` column. Refused with a plain reason: more than one visible sheet (named), a password, ZIP64, or a part that would expand past 64 MiB (192 MiB in all). The zip is read in-crate with `miniz_oxide` for deflate only. Made-up test workbooks and their generator are in `crates/readers/tests/xlsx/`. A zip with no workbook inside is still refused, now named as such.

## 0.3.3 (2026-12-04)

### Added

- **More CSV header profiles for card-issuer and bank exports**, rebuilt from public issuer and bank descriptions, each with its own made-up test file under `crates/readers/tests/csv/`. Quarter stores money in as positive and money out as negative, and each profile normalises to that convention:
  - **Apple Card** exports, whose signed amount sits in an `Amount (USD)` column and whose purchases are written positive. The `Merchant` column and the absence of a running-balance column mark it a card export, so purchases read as money out and payments as money in.
  - **Card exports that name the card column `Card No.`** (single signed amount, no balance): positive charges read as money out.
  - **Statements whose date header is abbreviated `Trans. Date`.** Read as written (bank convention: deposits positive, debits negative).
  - **Split `Deposit Amount`/`Withdrawal Amount` columns**, and `Credit (+)`/`Debit (-)`: the column names the side, so a deposit is money in and a withdrawal money out.

### Fixed

- **A card export that writes charges positive is no longer read with the direction backwards.** A CSV with a `Type` (or `Transaction Type`) column naming each line's side (Sale, Purchase, Charge → money out; Return, Refund → money in) now takes its direction from that column, with the amount read as a magnitude, so a `Sale` of `62.99` reads `amount_minor` `-6299` (money out) and a `Return` written `-2.99` reads `+299` (money in). Before, such a file read every line with no warning and every charge as money in, silently flipping every spend total. Debit/credit, signed-amount and OFX layouts were already correct and are unchanged. When the direction genuinely cannot be told (a `Type` column that names a charge but also holds a word that is neither a charge nor a refund, or a blank cell in such a column), the file is now refused with a plain reason naming the column and line rather than guessed, and two flags state the convention: `read --charges-positive` (a positive amount is a charge, money out) and `read --charges-negative` (a positive amount is money in). Covered by `crates/readers/tests/personal.rs` against the made-up statements in `fixtures/personal/avery` (every line of all seven layouts reads with the documented direction), plus unit tests in `crates/readers/tests/csv.rs`.
- **An ambiguous-date CSV is refused with a reason that says what to change.** When no reader reads a file whole and reading it as a bank CSV fails on its dates, the refusal now carries the CSV reader's own message: the ambiguous date column, the line its dates start on, and the fix (`--date-format %m/%d/%Y` for month first, or change the export's date setting). Before, such a file was refused only with the generic "no reader reads this file whole", which did not say why. The date-ambiguity messages also name the column and line when reading explicitly with `--as csv`.
- **Refusal and other user-facing messages no longer name `quarter import`, a command this split binary does not expose.** The bank-file refusal, the "another processor's export" refusal, the Shopify payouts gap note, the CSV "another processor's export" refusal, and `check`'s `closest`/`reads_as` command strings now point at `quarter-ingest read --as KIND`. A new test (`crates/readers/tests/no_stale_commands.rs`) scans every source string in the `readers` crate and fails if any names `quarter import`, `quarter files` or `quarter run`.

## 0.3.2 (2026-12-04)

The first release from this repository.

### Added

- **`quarter-ingest check` names a format it has no reader for, instead of blaming the closest reader.** A file no reader reads whole, but which plainly is an MT940 statement, a camt.052 or camt.054 message, a pain.001, pain.002 or pain.008 file, a QuickBooks IIF or Quicken QIF export, a SAP MultiCash export or a BRS statement, is now refused with "this looks like ...; Quarter Ingest has no ... reader yet", and `check` gives `"detected"` beside `reads_as`. Before, most of these were refused with an unrelated reader's complaint, such as a PayPal download missing its Date column. Files a reader reads are unchanged, and a file with no known signature keeps the old message. On the public sample files, 97 refusals now name their format (IIF 40, camt.054 21, MT940 17, camt.052 10, QIF 5, pain.001 4).
- **Readers for event files**: `--as stripe-events` reads a processor's event export (JSON lines) and `--as events-log` reads an app's processed-event log (CSV), each record citing its line and never carrying an event's payload. Quarter Proofs webhooks reads both through this binary. Pinned by `crates/quarter-files/tests/events_contract.rs`.
- **`read --mask` and the MCP read now mask email addresses in the text shown.** An email (a local part, an `@`, and a domain whose last label is at least two letters, with a dot between two non-empty labels) is shown as its first character, `***` and the domain kept: `jane.doe@example.com` becomes `j***@example.com`. This is on the display path only, on top of `schema::mask`; receipts and record bytes are unchanged, and names are never masked. `@handle`, `a@b` with no dot, `10@12.50` (a quantity at a price), a trailing-dot domain, a non-ASCII local part, amounts and dates are left alone, and masking twice changes nothing.
- Quarter Ingest is now its own repository, split out of the `quarter` monorepo with its history intact: the `readers`, `schema` and `quarter-files` crates, the `quarter.files` Python client, the `examples/ingest` job, and the fixtures its tests read.

### Changed

- **A Stripe Payouts report row whose payout id is not a payout is refused at its line.** A payout row whose id does not start `po_` (a charge id, say) was read before as a payout. It never changed a Quarter Proofs answer to landed or failed, but it was not a payout Stripe wrote. Test-mode and connected-account payouts start `po_` too and read as before. A payout with a positive gross is a negative payout, a debit from the bank, and still reads.
- **Corrected:** the `read_file` MCP tool said "Text is masked", but it masked long digit runs and card numbers only. Its description, the `--mask` help and the docs now say what is masked (long digit runs, card numbers and email addresses) and that names are not.
- The workspace holds only the ingest crates (`crates/readers`, `crates/schema`, `crates/quarter-files`); the receipt crate moved to its own repository.
- `python/tests/test_files.py` reads its payouts sample from `fixtures/exports/payouts.csv`, a copy kept in this repository, instead of a path in another tool's examples.
- `SECURITY.md`, `CONTRIBUTING.md`, `NOTICE` and `docs/threat-model.md` are cut to the ingest tool; the receipt, verifier and plugin parts moved with their repositories.

The reader, contract and masking behaviour is unchanged from the split point.
- Dependencies: `jsonschema` 0.64 (from 0.60) for the `schema` crate's tests only (a dev-dependency; the binary does not use it); ruff 0.17.6 for the Python client's lint.

## Before the split

Versions 0.3.1 and earlier were released from [quarterso/quarter](https://github.com/quarterso/quarter); their changes are in [its CHANGELOG](https://github.com/quarterso/quarter/blob/main/CHANGELOG.md). Quarter Ingest's first release from this repository is 0.3.2.
