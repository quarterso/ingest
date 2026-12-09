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
2. Entries (PM, 2026-12-09). Lines group by date, source and Related account for the whole-group balance check; inside
   a group, a line in account A naming B pairs one to one with a line in B naming A for the opposite amount, and each
   pair is one entry (`pair-A-B`, its two rows). Identical candidates pair in row order: the pairs are
   indistinguishable, so every figure and every duplicate check comes out the same, and each entry cites its own rows.
   A line naming several accounts (an invoice with tax) is one entry with the lines that name it back (`txn-A`).
   Reason: two payments on one day between the same accounts must stay two payments downstream; grouping never
   merges lines, every line stays its own record citing its own row.
3. Leftovers (PM, 2026-12-09). After one-to-one pairing, a group's leftover lines that net to zero are one entry
   (`txn-A`): a payment applied to two invoices, or two split payments on one day between the same accounts, since the
   file cannot tell which lines belong to which payment. No amount is merged or lost: every line is still its own
   record. Only leftovers that do not net to zero are one-sided, each its own entry (`row-A`), listed in the head.
4. Opening (PM, 2026-12-09), a deliberate change from the spec's literal "none of them becomes a record": an account
   whose Opening Balance cell is a literal value gives an `opening_balance_line` record, exactly as the Xero Account
   Transactions CSV reader does, so Proofs' tie-out, schedule and aging read a Xero ledger's opening the same way. A
   formula or blank opening gives no record and the head says "opening not stated". Total, Net movement and Closing
   Balance stay structure only.
5. Formulas are never evidence. In a workbook whose header is one of the two Xero ledger headers, every formula cell
   reads as not stated, whatever value it saved or none; the closing check runs only on a literal Closing Balance, and
   totals Ingest adds from the lines are labelled computed. The Running Balance column is never read.
