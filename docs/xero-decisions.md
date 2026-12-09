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
6. Unbalanced whole transaction (PM, 2026-12-09). A transaction whose every side is in the file (each Related account
   has its own section, and a line of that account in the same date and source names this line's account back) but
   whose lines do not add up to zero is refused, naming its rows. One-sided stays only for lines whose Related
   account has no section in the file or no counterpart line. Reason: the spec's whole-transaction balance check
   applies when every side is in the file; calling such a transaction one-sided would hide a real disagreement.
7. No Opening Balance row (PM, 2026-12-09) is the same as blank opening cells: "opening not stated", no
   opening_balance_line, and the closing check is not run. Reason: a closing cannot be checked against an opening the
   file never states, and Ingest does not assume zero. An opening is stated or not stated, never "computed".
8. Related account names are emitted as the matching account heading's exact text in the head (the match ignores case
   and extra spaces), so consumers compare exact strings; a name with no section stays as written. Reason: Ingest
   matches case-insensitively, consumers do not.
9. Merging (PM, 2026-12-09). Inside a leftover group that nets to zero and holds two or more lines naming several
   accounts (two invoices), lines are first grouped by Reference. If every sub-group nets to zero, each is its own
   entry, and exact copies (same accounts and amounts) are separate entries in row order, as decision 2. Otherwise the
   group stays one entry and the head lists it in `merged` with its rows and the note "the file does not show which
   lines belong together". Reason: two invoices must not become one entry when the file can tell them apart, and must
   not be split by a guess when it cannot.
10. Split plus stray (PM, 2026-12-09). In a leftover group that does not net to zero, when exactly one set of lines
   (over two or more accounts) nets to zero, that set is one entry and the rest are one-sided. None or several sets:
   nothing is guessed; with none and every side in the file the group is refused (decision 6), otherwise one-sided.
   The search is limited to groups of 12 lines because it tries every subset, which grows as 2^n; beyond 12 the reader
   does not guess and marks the lines one-sided.
11. Formula Total ranges and period (PM, 2026-12-09). In General Ledger Detail a Total =SUM(...) whose range is not the
   account's lines is refused, naming the account, the formula and the rows it should cover, as in Account
   Transactions; a formula of any other shape stays "totals not stated". A line dated outside the title's period is
   refused, naming the row and the period. A formula in a line's Debit, Credit or Date is refused as a formula; an
   account heading without a code is refused; a report where every account says "No transactions" reads with no
   record. Refusals of an .xlsx say "file", not "CSV file".
