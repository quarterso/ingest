# Formats, and what each reader was tested on

**Real** means a file the provider's own product made, from a sandbox or demo company. **Sample** means a file a publisher or an open-source project offers, not confirmed as product output. **Ours** means a test file Quarter wrote. **Doc** means only the publisher's description was available.

Sample counts were measured on 2026-12-01 against an earlier build of these readers (Quarter engine 789c399), over a local collection of public sample files that is not part of this repository.

| `--as` | Format | Tested on | Result |
|---|---|---|---|
| bank-file | OFX and QFX | Sample (29), ours | 12 of 29 samples read, 2 more with rows skipped |
| bank-file | BAI2 | Sample (23), ours | 4 of 23 read |
| bank-file | camt.053 | Sample (19 run), ours | 7 of 19 read |
| bank-file | NACHA ACH | Sample (48, one per SEC code), ours | 30 of 48 read, 4 more with rows skipped |
| csv | Bank statement CSVs and card-issuer exports | Sample (21 public files from five open-source parser test suites, run on the 2026-12-04 build); common US bank and card-issuer layouts rebuilt from public descriptions | 10 of 21 samples read whole at default settings on the 2026-12-04 build (4 of 20 on the 2026-12-01 build). Each of the other 11 is refused with its reason: 5 need column names given (`--date`, `--amount`), 3 have ambiguous or malformed dates, 2 have debit and credit columns that disagree on sign, 1 is not UTF-8. Card-issuer and bank profiles: Apple Card, card exports naming a "Card No." column, statements whose date header is "Trans. Date", and split "Deposit Amount"/"Withdrawal Amount" columns, each with its own test file |
| stripe | Balance change from activity, itemized payout reconciliation | Doc, 1 sample, ours | Our files and the sample read; no Stripe-made file tested |
| shopify-payouts | Shopify Payments payouts | Doc, 3 samples | Reader exists; sample results not recorded |
| shopify-payout-transactions | Shopify Payments payout transactions | Doc, ours | Ours read |
| paypal-activity | PayPal activity download | **Real** (one business sandbox download) | Reader exists; result on the real file not recorded |
| paypal-settlement | PayPal settlement report | Doc | Reader exists; no file to test |
| adyen-settlement-details | Adyen settlement details | Doc, 25 samples | Reader exists; sample results not recorded |
| amazon-settlement | Amazon flat file V2 settlement | Doc, 6 samples, ours | Reader exists; ours read |
| books | QuickBooks Online general ledger, account list, journal, trial balance | Ours, described by third parties | Ours read; no real file tested |
| books | Xero general ledger, journal, trial balance, chart of accounts | **Real** (Xero demo company), ours | Ours read; the real chart of accounts export is refused today |
| books | QuickBooks Online A/R aging summary (CSV), Xero accounts receivable aging summary (.xlsx) | **Real** (QuickBooks sample company, Xero US demo company) | Both read; every total row checked against its customer rows |
| books | QuickBooks Online general ledger with a Distribution account column, read with its Account List (`--accounts`) | **Real** (QuickBooks sample company), read locally; invented fixtures in the same layouts | Read as `ledger_line`, debits positive; every Total for row checked; every account ties to the real trial balance |
| books | Xero account transactions (.xlsx) | **Real** (Xero US demo company), read locally; an invented fixture in the same layout | Read as `ledger_line` (each with `entry_basis`) and `opening_balance_line`; every account total and closing balance checked |
| books | Xero general ledger detail (.xlsx) | **Real** (Xero US demo company), read locally; invented fixtures in `fixtures/xero` | Read as `ledger_line` and `opening_balance_line`; formula cells are never stated figures (see below); lines whose other side is not in the file are listed in the head line |
| books | QuickBooks Online A/P aging summary (CSV), Xero accounts payable aging summary (.xlsx) | **Real** (QuickBooks sample company, Xero US demo company), read locally; invented fixtures in the same layouts | Both read as `payable_aging_line`; every total row checked |
| vendors | Vendor lists | Ours | Ours read |

Xero ledger exports (`xero-general-ledger-detail`, `xero-account-transactions`), what the head line (`read --schema-version`, `check`, and the MCP `read_file` result's `head`, which is the same head line without its contract fields and masked as records are) says beside the records. Both are detected by their own header row, and every record cites its sheet row.

- `format`: the format's name.
- `accounts`: one object per account, in file order: `opening` (`stated` or `not stated`; a formula, blank or missing opening is not stated and its closing is not checked), `closing` (`stated` or `not stated`), `closing_check` (`ties`, or `not run`), `totals` (`stated` when the Total row is typed, `computed` when it is a formula and Ingest worked the total out from the lines), and `says`, the plain words `opening not stated`, `closing not stated` and `totals not stated` (the Total row is a formula) where they apply.
- `one_sided` (General Ledger Detail only): the lines whose other side is not in the file, as `{rows, account, source, date, related, note}`, where `note` is "the other side of this transaction is not in the file". Each is still a record of its own account, with the Related account named in `related`; nothing balances it by guessing.
- `merged` (General Ledger Detail only): entries that may hold more than one transaction, as `{rows, source, date, note}`, where `note` is "the file does not show which lines belong together" (two invoices no Reference can tell apart). `related` in `one_sided` is each Related account as its account heading writes it. A transaction whose every side is in the file but does not balance is refused.

A formula cell is never evidence: with a saved value, a saved 0 or none, it is not stated. Only a typed number is a stated opening, total, net movement or closing. A typed Total row, Net movement or Closing Balance that disagrees with the lines refuses the file, naming its row; a Closing Balance is checked against the opening plus the lines only when both are typed, and an account whose closing is a formula says `closing not stated`. A stated Opening Balance is an `opening_balance_line` (as of the day before the period); one that is a formula or blank is not, and the account says `opening not stated`. The Running Balance column is never read. Summary rows (Opening Balance, `Total <account>`, Net movement, Closing Balance, the final Total, "No transactions within this period") are structure, never ledger lines. A date must be a date cell (an Excel day number); a text date in a transaction row is refused. Xero writes a different Reference on a transaction's two sides, so General Ledger Detail lines are grouped by date, source and the Related account column, never by Reference: a line pairs with the line that names it back at the opposite amount (identical candidates in row order), a line naming several accounts (an invoice) forms one entry with the lines that name it back, and what is left forms one entry when it nets to zero. Anything else is its own entry and one-sided. The `entry` ids are `pair-A-B` (two rows), `txn-A` (more rows, A the first) and `row-A` (one line); `entry_basis` is `paired` for the first two and `single` for the last. Every line stays its own record.

Books currency, and its limit: a books file that names a currency other than USD reads only with `--currency` naming that currency. The one form tested is a Currency column with the code on each line (`CAD`). That form is our understanding of how QuickBooks Online adds a currency to a multicurrency company's ledger; it is not taken from a real multicurrency export, and no such export has been tested. A header such as `Amount (CAD)` is detected as naming CAD, but a file headed that way is not read as a ledger: it is refused as unrecognised.

Not read at all: MT940, QIF, camt.052 and camt.054, IIF, NetSuite, Square.

Before any number here is quoted anywhere, rerun it on this repository's build.
