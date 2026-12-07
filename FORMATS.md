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
| books | Xero general ledger, journal, trial balance, chart of accounts | **Real** (Xero demo company), ours | Ours read; the real general ledger detail and chart of accounts exports are refused today |
| books | QuickBooks Online A/R aging summary (CSV), Xero accounts receivable aging summary (.xlsx) | **Real** (QuickBooks sample company, Xero US demo company) | Both read; every total row checked against its customer rows |
| books | QuickBooks Online general ledger with a Distribution account column, read with its Account List (`--accounts`) | **Real** (QuickBooks sample company), read locally; invented fixtures in the same layouts | Read as `ledger_line`, debits positive; every Total for row checked; every account ties to the real trial balance |
| books | Xero account transactions (.xlsx) | **Real** (Xero US demo company), read locally; an invented fixture in the same layout | Read as `ledger_line` (each with `entry_basis`) and `opening_balance_line`; every account total and closing balance checked |
| books | QuickBooks Online A/P aging summary (CSV), Xero accounts payable aging summary (.xlsx) | **Real** (QuickBooks sample company, Xero US demo company), read locally; invented fixtures in the same layouts | Both read as `payable_aging_line`; every total row checked |
| vendors | Vendor lists | Ours | Ours read |

Books currency, and its limit: a books file that names a currency other than USD reads only with `--currency` naming that currency. The one form tested is a Currency column with the code on each line (`CAD`). That form is our understanding of how QuickBooks Online adds a currency to a multicurrency company's ledger; it is not taken from a real multicurrency export, and no such export has been tested. A header such as `Amount (CAD)` is detected as naming CAD, but a file headed that way is not read as a ledger: it is refused as unrecognised.

Not read at all: MT940, QIF, camt.052 and camt.054, IIF, NetSuite, Square.

Before any number here is quoted anywhere, rerun it on this repository's build.
