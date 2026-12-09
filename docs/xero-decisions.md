# Xero ledger readers: decisions

The spec is quarterso/memory specs/ingest-xero-ledger/SPEC.md (786c709). One line each, with the reason.
No figure or name from the Xero demo company appears here or in any fixture: the demo exports stay off every repository.

1. Step 0, why the demo General Ledger Detail showed one-sided transactions (read cell by cell, 2026-12-09):
   nothing is missing from the export. Every Receivable Payment that Ingest 0.3.9 called one-sided has its other side
   in the file: the bank account's section holds one line, and the Accounts Receivable section holds the matching
   line, same date, same source, same description and the opposite amount, each naming the other as its Related
   account. Xero writes a different Reference on the two sides (the bank side carries the invoice number, the
   receivable side the invoice's own reference text; a Payable Payment shows the same with a prefix on one side), so a
   transaction grouped by Reference splits in two and neither half balances. Two Receivable Invoices were refused for
   a second reason: their lines balance in the file (one receivable debit against a sales-tax credit and two revenue
   credits that sum to it), but two of the revenue lines read alike (same date, source and reference) and the grouping
   lost one. Neither invoice is before the period and no account is outside the export.
   So the reader pairs a transaction's lines by date, source and the Related account column (each line names the
   accounts on its other side), never by Reference alone, and keeps every line, alike or not. The header's one-sided
   note lists only lines that still have no counterpart after that pairing, and its wording says the file does not
   show the other side ("the other side of this transaction is not in the file"), without guessing why.
