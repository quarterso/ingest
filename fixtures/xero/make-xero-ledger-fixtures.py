#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Write the invented Xero ledger workbooks in fixtures/xero. Standard library only; run it to regenerate them:

    python3 -I fixtures/xero/make-xero-ledger-fixtures.py

Two Xero US report shapes, as Xero writes them (title rows, a header row, an account heading row per account, an
Opening Balance row, the lines with their dates as Excel day numbers in a date format, then Total, Net movement and
Closing Balance rows and a final Total). Running Balance and Total cells are formulas marked ca="1"; Opening, Net
movement and Closing Balance cells are typed numbers. Every name, code, reference and amount here is invented: no
vendor file is read or copied. The files are byte for byte reproducible.

Each workbook below says what it plants. crates/quarter-files/tests/xero_ledger.rs pins the records and header notes each one must read to.
"""

import zipfile
from datetime import date
from decimal import Decimal
from pathlib import Path
from xml.sax.saxutils import escape

HERE = Path(__file__).resolve().parent
M = "http://schemas.openxmlformats.org/spreadsheetml/2006/main"
R = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
FIXED = (2026, 12, 1, 0, 0, 0)

D = Decimal


def serial(y, m, d):
    return (date(y, m, d) - date(1899, 12, 30)).days  # the 1900 date system, as Xero writes it


def col(i):
    return chr(65 + i)


def num(v):
    s = format(D(v).quantize(D("0.01")), "f")
    s = s.rstrip("0").rstrip(".") if "." in s else s
    return "0" if s in ("", "-0") else s


def cell(ref, value, strings):
    """str -> shared string; int/Decimal -> typed number; ("day", n) -> a date-format day number;
    ("f", formula, cached) -> a formula Xero marks to calculate, with its cached value (None: no <v> at all)."""
    if isinstance(value, tuple) and value[0] == "day":
        return f'<c r="{ref}" s="1"><v>{value[1]}</v></c>'
    if isinstance(value, tuple) and value[0] == "f":
        v = "" if value[2] is None else f"<v>{num(value[2])}</v>"
        return f'<c r="{ref}"><f ca="1">{escape(value[1])}</f>{v}</c>'
    if isinstance(value, str):
        if value not in strings:
            strings.append(value)
        return f'<c r="{ref}" t="s"><v>{strings.index(value)}</v></c>'
    return f'<c r="{ref}"><v>{num(value)}</v></c>'


def write(name, rows):
    strings, out = [], []
    for r, values in rows:
        cells = "".join(cell(f"{col(i)}{r}", v, strings) for i, v in enumerate(values) if v is not None)
        out.append(f'<row r="{r}">{cells}</row>')
    sheet = f'<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="{M}"><sheetData>{"".join(out)}</sheetData></worksheet>'
    sst = "".join(f"<si><t>{escape(s)}</t></si>" for s in strings)
    parts = {
        "[Content_Types].xml": '<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/'
        'package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/'
        'workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/></Types>',
        "xl/workbook.xml": f'<?xml version="1.0" encoding="UTF-8"?><workbook xmlns="{M}" xmlns:r="{R}"><sheets><sheet '
        'name="Report" sheetId="1" r:id="rId1"/></sheets></workbook>',
        "xl/_rels/workbook.xml.rels": '<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.'
        f'openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{R}/worksheet" Target="worksheets/'
        f'sheet1.xml"/><Relationship Id="rId2" Type="{R}/sharedStrings" Target="sharedStrings.xml"/><Relationship Id="rId3" '
        f'Type="{R}/styles" Target="styles.xml"/></Relationships>',
        "xl/sharedStrings.xml": f'<?xml version="1.0" encoding="UTF-8"?><sst xmlns="{M}" count="{len(strings)}">{sst}</sst>',
        "xl/worksheets/sheet1.xml": sheet,
        "xl/styles.xml": f'<?xml version="1.0" encoding="UTF-8"?><styleSheet xmlns="{M}"><numFmts count="1"><numFmt '
        'numFmtId="165" formatCode="dd mmm yyyy"/></numFmts><cellXfs count="2"><xf numFmtId="0"/><xf numFmtId="165" '
        'applyNumberFormat="1"/></cellXfs></styleSheet>',
    }
    with zipfile.ZipFile(HERE / name, "w", zipfile.ZIP_DEFLATED) as z:
        for part, text in parts.items():
            info = zipfile.ZipInfo(part, date_time=FIXED)
            info.compress_type = zipfile.ZIP_DEFLATED
            z.writestr(info, text)


def split(v):
    """Signed (debits positive) -> (debit, credit) as two unsigned numbers."""
    v = D(v)
    return (v, D(0)) if v >= 0 else (D(0), -v)


# A line: (day, source, description, reference, signed amount, related account); day None = "No transactions".
# `text_date` replaces one line's date with text, `closing` is "literal" (the true figure), "formula" or a wrong figure,
# `total` is "cached0" (a formula with 0 saved, as Xero writes it) or "nocache", `running` is "zero", "stale" or
# "correct": what the Running Balance formulas have saved.
class Ledger:
    def __init__(self, title="General Ledger Detail", currency_note=None):
        self.rows = [
            (1, [title]),
            (2, ["Example Gardens Co. (US)"]),
            (3, ["For the period November 1, 2026 to November 30, 2026"]),
            (4, ["Date", "Source", "Description", "Reference", "Debit", "Credit", "Running Balance", "Related account"]),
        ]
        self.r = 6
        self.totals = []
        self.map = {}  # a note of where each thing landed, printed when the generator runs

    def account(self, heading, opening, lines, closing="literal", total="cached0", running="zero",
                text_date=None, opening_shown="literal", line_formula=None, sum_to=None):
        t = lambda f: ("f", f, None if total == "nocache" else 0)
        self.rows.append((self.r, [heading]))
        self.map[heading] = {"heading": self.r}
        self.r += 1
        dr, cr = split(opening)
        o = self.r
        if opening_shown == "none":  # no Opening Balance row at all
            o = self.r - 1
        elif opening_shown == "formula":  # the opening cells are formulas (saved as 0): not stated
            dr, cr = ("f", f"SUM(E{o}:E{o})", 0), ("f", f"SUM(F{o}:F{o})", 0)
        elif opening_shown == "empty":  # the opening cells are blank: not stated
            dr = cr = None
        if opening_shown != "none":
            self.rows.append((o, ["Opening Balance", None, None, None, dr, cr,
                                  ("f", f"(E{o} - F{o})", 0 if running != "correct" else opening), None]))
            self.r += 1
        self.map[heading]["opening"] = o
        bal, prev, first, ds, cs = D(opening), o, self.r, D(0), D(0)
        self.map[heading]["lines"] = []
        for i, (day, source, desc, ref, amount, related) in enumerate(lines):
            r = self.r
            if day is None:
                self.rows.append((r, [None, None, desc, None, D(0), D(0), ("f", f"((G{prev} + E{r}) - F{r})", 0), None]))
            else:
                d, c = split(amount)
                bal += D(amount)
                ds, cs = ds + d, cs + c
                cached = {"zero": 0, "stale": D("999.99") + i, "correct": bal}[running]
                shown = text_date if text_date and i == 0 else ("day", serial(*day))
                if line_formula and i == 0:  # the first line's Debit or Credit is a formula, not a number
                    d, c = (("f", "E1+0", 0), c) if line_formula == "debit" else (d, ("f", "F1+0", 0))
                self.rows.append((r, [shown, source, desc, ref, d, c, ("f", f"((G{prev} + E{r}) - F{r})", cached),
                                      related]))
                self.map[heading]["lines"].append(r)
            prev = r
            self.r += 1
        last = self.r - 1
        tr = self.r
        self.rows.append((tr, [f"Total {heading}", None, None, None, t(f"SUM(E{first}:E{sum_to or last})"),
                               t(f"SUM(F{first}:F{last})"), t(f"G{last}"), None]))
        self.totals.append(tr)
        self.rows.append((tr + 1, ["Net movement", None, None, None, ds, cs, ds - cs, None]))
        cl = D(opening) + ds - cs
        if closing == "formula":
            self.rows.append((tr + 2, ["Closing Balance", None, None, None, ("f", f"(E{o} + SUM(E{first}:E{last}))", 0),
                                       ("f", f"(F{o} + SUM(F{first}:F{last}))", 0), ("f", f"G{last}", 0), None]))
        else:
            if closing != "literal":
                cl = D(closing)
            cd, cc = split(cl)
            self.rows.append((tr + 2, ["Closing Balance", None, None, None, cd, cc, ("f", f"G{last}", 0), None]))
        self.map[heading].update(total=tr, net=tr + 1, closing=tr + 2)
        self.r = tr + 4  # a blank row between accounts

    def finish(self, name, total="cached0"):
        t = lambda f: ("f", f, None if total == "nocache" else 0)
        refs = lambda c: ",".join(f"{c}{x}" for x in self.totals)
        self.rows.append((self.r, ["Total", None, None, None, t(f"SUM({refs('E')})"), t(f"SUM({refs('F')})"),
                                   t(f"SUM({refs('G')})"), None]))
        self.map["final total"] = self.r
        write(name, self.rows)
        print(name, self.map)


BANK, AR, TAX, SALES, RENT, HIST = (
    "090 - Checking Account", "120 - Accounts Receivable", "200 - Sales Tax", "400 - Studio Sales", "640 - Rent",
    "255 - Historical Adjustment")
RP, SM, RI = "Receivable Payment", "Spend Money", "Receivable Invoice"


def d(n):
    return (2026, 11, n)


# (a) Every row kind, several accounts. Planted: a payment whose two sides carry different References (the bank side
# the invoice number, the receivable side its own text); an invoice (a receivable debit, a tax credit and two ALIKE
# revenue credits: same date, source, reference and amount) that balances as a whole; two same-day payments between
# the same two accounts with DIFFERENT amounts and different References on each side; an account with no lines
# ("No transactions within this period"); every Opening, Net movement and Closing Balance a typed number.
def all_row_kinds():
    g = Ledger()
    g.account(BANK, 10000, [
        (d(3), RP, "Payment: Fern Studio", "INV-9001", 575, AR),
        (d(5), SM, "Rent November", "RENT-11", -1200, RENT),
        (d(10), RP, "Payment: Wren Cafe", "INV-9002", 200, AR),
        (d(10), RP, "Payment: Wren Cafe", "INV-9003", 340, AR),
    ])
    g.account(AR, 2000, [
        (d(3), RP, "Payment: Fern Studio", "Fern order, November", -575, BANK),
        (d(10), RP, "Payment: Wren Cafe", "Wren order, first", -200, BANK),
        (d(10), RP, "Payment: Wren Cafe", "Wren order, second", -340, BANK),
        (d(12), RI, "Invoice: Birch Gallery", "INV-9004", 1080, f"{TAX}, {SALES}"),
    ])
    g.account(HIST, -900, [(None, None, "No transactions within this period", None, 0, None)])
    g.account(TAX, -100, [(d(12), RI, "Invoice: Birch Gallery", "INV-9004", -80, AR)])
    g.account(SALES, 0, [
        (d(12), RI, "Invoice: Birch Gallery", "INV-9004", -500, AR),
        (d(12), RI, "Invoice: Birch Gallery", "INV-9004", -500, AR),
    ])
    g.account(RENT, 0, [(d(5), SM, "Rent November", "RENT-11", 1200, BANK)])
    g.finish("gl-all-row-kinds.xlsx")


# (b) Total rows are formulas with no cached value at all (and a final Total the same): the Ingest-computed totals
# are labelled computed, never used to tie anything.
def formula_total_no_cache():
    g = Ledger()
    g.account(BANK, 1000, [(d(4), "Receive Money", "Market stall takings", "MS-1", 300, SALES)], total="nocache")
    g.account(SALES, 0, [(d(4), "Receive Money", "Market stall takings", "MS-1", -300, BANK)], total="nocache")
    g.finish("gl-formula-total-no-cache.xlsx", total="nocache")


# (c) A one-sided payment: the bank section holds a Receivable Payment whose receivable side is truly absent (no
# Accounts Receivable section in the file); a rent payment in the same file pairs with its own other side.
def one_sided():
    g = Ledger()
    g.account(BANK, 5000, [
        (d(6), RP, "Payment: Alder Pottery", "INV-9101", 250, AR),
        (d(8), SM, "Rent November", "RENT-11", -1200, RENT),
    ])
    g.account(RENT, 0, [(d(8), SM, "Rent November", "RENT-11", 1200, BANK)])
    g.finish("gl-one-sided-payment.xlsx")


# (d) A literal Closing Balance that is not opening + lines (1000 + 200 = 1200, the file says 1300): refused, naming
# the Closing Balance row of the bank account.
def closing_disagrees():
    g = Ledger()
    g.account(BANK, 1000, [(d(4), "Receive Money", "Market stall takings", "MS-1", 200, SALES)], closing=1300)
    g.account(SALES, 0, [(d(4), "Receive Money", "Market stall takings", "MS-1", -200, BANK)])
    g.finish("gl-closing-disagrees.xlsx")


# (e) A Closing Balance whose cells are formulas (cached 0, which disagrees with the lines): not stated, the check
# is not run for that account, the file reads. The sales account keeps a literal closing, checked and agreeing.
def closing_formula():
    g = Ledger()
    g.account(BANK, 1000, [(d(4), "Receive Money", "Market stall takings", "MS-1", 200, SALES)], closing="formula")
    g.account(SALES, 0, [(d(4), "Receive Money", "Market stall takings", "MS-1", -200, BANK)])
    g.finish("gl-closing-formula.xlsx")


# (i) Opening Balance cells that are not typed numbers: the bank account's are blank, the sales account's are formulas
# (saved as 0). Neither gives an opening_balance_line, and the head says "opening not stated". The Closing Balances are
# typed and the lines are the same as (e)'s, so the file reads and nothing is checked against a made-up opening.
def opening_not_stated():
    g = Ledger()
    g.account(BANK, 1000, [(d(4), "Receive Money", "Market stall takings", "MS-1", 200, SALES)], opening_shown="empty")
    g.account(SALES, 0, [(d(4), "Receive Money", "Market stall takings", "MS-1", -200, BANK)], opening_shown="formula")
    g.finish("gl-opening-not-stated.xlsx")


# (f) Running Balance cells are formulas whose saved values disagree with the lines (stale), and the same file with
# correct saved values: the records are the same, because the column is never read.
def running_balance():
    for name, running in (("gl-running-balance-stale.xlsx", "stale"), ("gl-running-balance-correct.xlsx", "correct")):
        g = Ledger()
        g.account(BANK, 1000, [
            (d(4), "Receive Money", "Market stall takings", "MS-1", 200, SALES),
            (d(9), SM, "Packaging", "PK-7", -75, "310 - Supplies"),
        ], running=running)
        g.account(SALES, 0, [(d(4), "Receive Money", "Market stall takings", "MS-1", -200, BANK)], running=running)
        g.account("310 - Supplies", 0, [(d(9), SM, "Packaging", "PK-7", 75, BANK)], running=running)
        g.finish(name)


# (g) Two IDENTICAL same-day payments (same date, source, accounts and amount; different References): four lines,
# each its own record, none merged or dropped, and the whole thing balances. Standalone, for the duplicate check.
def identical_payments():
    g = Ledger()
    g.account(BANK, 2000, [
        (d(11), RP, "Payment: Cove Bakery", "INV-9201", 125, AR),
        (d(11), RP, "Payment: Cove Bakery", "INV-9202", 125, AR),
    ])
    g.account(AR, 500, [
        (d(11), RP, "Payment: Cove Bakery", "Cove order A", -125, BANK),
        (d(11), RP, "Payment: Cove Bakery", "Cove order B", -125, BANK),
    ])
    g.finish("gl-identical-payments.xlsx")


# (j) A split payment: one bank line of 100.00 against two receivable lines of 60.00 and 40.00 (same day, same source,
# each naming the other side). After one-to-one pairing the leftovers net to zero: ONE entry of three lines, nothing
# one-sided. Standalone.
def split_payment():
    g = Ledger()
    g.account(BANK, 1000, [(d(13), RP, "Payment: Dune Framers", "INV-9301", 100, AR)])
    g.account(AR, 500, [
        (d(13), RP, "Payment: Dune Framers", "Dune order, part 1", -60, BANK),
        (d(13), RP, "Payment: Dune Framers", "Dune order, part 2", -40, BANK),
    ])
    g.finish("gl-split-payment.xlsx")


# (k) Two split payments the same day between the same accounts: 100 against 60 + 40, and 50 against 30 + 20. The
# leftovers of the group net to zero: ONE entry of six lines, six records, nothing one-sided. Standalone.
def two_split_payments():
    g = Ledger()
    g.account(BANK, 1000, [
        (d(13), RP, "Payment: Dune Framers", "INV-9301", 100, AR),
        (d(13), RP, "Payment: Dune Framers", "INV-9302", 50, AR),
    ])
    g.account(AR, 500, [
        (d(13), RP, "Payment: Dune Framers", "Dune order, part 1", -60, BANK),
        (d(13), RP, "Payment: Dune Framers", "Dune order, part 2", -40, BANK),
        (d(13), RP, "Payment: Dune Framers", "Dune order, part 3", -30, BANK),
        (d(13), RP, "Payment: Dune Framers", "Dune order, part 4", -20, BANK),
    ])
    g.finish("gl-two-split-payments.xlsx")


# (h) A text date in a transaction row ("07 Nov 2026" typed as text, not a day number): refused as before.
def text_date():
    g = Ledger()
    g.account(BANK, 1000, [(d(4), "Receive Money", "Market stall takings", "MS-1", 200, SALES)], text_date="04 Nov 2026")
    g.account(SALES, 0, [(d(4), "Receive Money", "Market stall takings", "MS-1", -200, BANK)])
    g.finish("gl-text-date.xlsx")


# Account Transactions: one account, the columns Date, Contact, Description, Reference, Gross, Debit, Credit, Running
# Balance, Related account; a Total row of SUM formulas, a typed Closing Balance, and a final Total that points back
# at the Total row (=E<n>), all saved as 0.
def account_transactions(name="account-transactions.xlsx", debit_to=None):
    rows = [
        (1, ["Account Transactions"]),
        (2, ["Example Gardens Co. (US)"]),
        (3, ["For the period November 1, 2026 to November 30, 2026"]),
        (4, ["Date", "Contact", "Description", "Reference", "Gross", "Debit", "Credit", "Running Balance",
             "Related account"]),
        (6, [BANK]),
        (8, ["Opening Balance", None, None, None, D(5000), D(5000), D(0), ("f", "(F8 - G8)", 0), None]),
    ]
    lines = [
        (d(3), "Fern Studio", "Payment: Fern Studio", "INV-9001", 575, AR),
        (d(5), "Harbor Lane Properties", "Rent November", "CHK-55", -1200, RENT),
        (d(18), "Wren Cafe", "Cash sale", None, 150, SALES),
    ]
    r, prev, ds, cs, bal = 9, 8, D(0), D(0), D(5000)
    for day, contact, desc, ref, amount, related in lines:
        dr, cr = split(amount)
        ds, cs, bal = ds + dr, cs + cr, bal + D(amount)
        rows.append((r, [("day", serial(*day)), contact, desc, ref, D(amount), dr, cr,
                         ("f", f"((H{prev} + F{r}) - G{r})", 0), related]))
        prev, r = r, r + 1
    last = r - 1
    rows.append((r, [f"Total {BANK}", None, None, None, ("f", f"SUM(E9:E{last})", 0), ("f", f"SUM(F9:F{debit_to or last})", 0),
                     ("f", f"SUM(G9:G{last})", 0), ("f", f"H{last}", 0), None]))
    cd, cc = split(bal)
    rows.append((r + 1, ["Closing Balance", None, None, None, D(bal - 5000), cd, cc, ("f", f"H{last}", 0), None]))
    rows.append((r + 3, ["Total", None, None, None, ("f", f"E{r}", 0), ("f", f"F{r}", 0), ("f", f"G{r}", 0),
                         ("f", f"H{r}", 0), None]))
    write(name, rows)
    print(name, {"lines": list(range(9, last + 1)), "total": r, "closing": r + 1, "final": r + 3})


# ---- Round 2 (reviewer's findings): everything below only adds files; the files above are unchanged.


# (l) An invoice whose sides are all in the file but do not balance: a receivable debit of 110.00 against a tax credit
# of 20.00 and a revenue credit of 100.00. Refused, naming the three rows.
def invoice_unbalanced():
    g = Ledger()
    g.account(AR, 0, [(d(12), RI, "Invoice: Oak Hall", "INV-9401", 110, f"{TAX}, {SALES}")])
    g.account(TAX, 0, [(d(12), RI, "Invoice: Oak Hall", "INV-9401", -20, AR)])
    g.account(SALES, 0, [(d(12), RI, "Invoice: Oak Hall", "INV-9401", -100, AR)])
    g.finish("gl-invoice-unbalanced.xlsx")


# (m) A payment whose two sides are both in the file but differ: bank 100.00 against receivable 90.00. Refused.
def pair_unbalanced():
    g = Ledger()
    g.account(BANK, 1000, [(d(13), RP, "Payment: Pine Lane", "INV-9402", 100, AR)])
    g.account(AR, 500, [(d(13), RP, "Payment: Pine Lane", "Pine order", -90, BANK)])
    g.finish("gl-pair-unbalanced.xlsx")


# (n) No Opening Balance row on the bank account, and a typed Closing Balance (1250.00) that no opening of ours would
# explain: the opening is not stated, there is no opening_balance_line, and the closing check is not run.
def no_opening_row():
    g = Ledger()
    g.account(BANK, 1000, [(d(4), "Receive Money", "Market stall takings", "MS-1", 200, SALES),
                           (d(6), "Receive Money", "Market stall takings", "MS-2", 50, SALES)],
              closing=1250, opening_shown="none")
    g.account(SALES, 0, [(d(4), "Receive Money", "Market stall takings", "MS-1", -200, BANK),
                         (d(6), "Receive Money", "Market stall takings", "MS-2", -50, BANK)])
    g.finish("gl-no-opening-row.xlsx")


# (o) A Related account cell that writes the sales account in lower case (and one extra space): the head says
# the matching heading's own text.
def related_lower_case():
    g = Ledger()
    g.account(BANK, 1000, [(d(4), "Receive Money", "Market stall takings", "MS-1", 300, SALES),
                           (d(5), "Receive Money", "Market stall takings", "MS-2", 40, "400 -  studio sales")])
    g.account(SALES, 0, [(d(4), "Receive Money", "Market stall takings", "MS-1", -300, BANK)])
    g.finish("gl-related-lower-case.xlsx")


# (p) A formula in a line's Debit (and, in the second file, its Credit): refused, never read as an amount.
def line_formulas():
    for name, side in (("gl-line-debit-formula.xlsx", "debit"), ("gl-line-credit-formula.xlsx", "credit")):
        g = Ledger()
        amount = 200 if side == "debit" else -200
        g.account(BANK, 1000, [(d(4), "Receive Money", "Market stall takings", "MS-1", amount, SALES)], line_formula=side)
        g.account(SALES, 0, [(d(4), "Receive Money", "Market stall takings", "MS-1", -amount, BANK)])
        g.finish(name)


# (q) A date cell that is a formula (=DATE(2026,11,4)): refused, the message says the date is a formula.
def date_formula():
    g = Ledger()
    g.account(BANK, 1000, [(d(4), "Receive Money", "Market stall takings", "MS-1", 200, SALES)],
              text_date=("f", "DATE(2026,11,4)", None))
    g.account(SALES, 0, [(d(4), "Receive Money", "Market stall takings", "MS-1", -200, BANK)])
    g.finish("gl-date-formula.xlsx")


# (r) Every account says "No transactions" and its Opening Balance is a formula: no record, no refusal, the head lists
# both accounts.
def only_no_transactions():
    g = Ledger()
    g.account(BANK, 0, [(None, None, "No transactions within this period", None, 0, None)], opening_shown="formula")
    g.account(SALES, 0, [(None, None, "No transactions within this period", None, 0, None)], opening_shown="formula")
    g.finish("gl-only-no-transactions.xlsx")


# (s) An account heading with no code ("Petty Cash"): refused, naming the row.
def uncoded_heading():
    g = Ledger()
    g.account(BANK, 1000, [(d(4), "Receive Money", "Market stall takings", "MS-1", 200, SALES)])
    g.account("Petty Cash", 0, [(d(4), "Receive Money", "Market stall takings", "MS-1", -200, BANK)])
    g.finish("gl-uncoded-heading.xlsx")


# (t) Two different invoices the same day (110.00 and 220.00), each with its own Reference on every side: two entries.
# Two IDENTICAL invoices (same Reference too): two entries, in row order. Two invoices whose lines carry a different
# Reference on every line, so no Reference splits them: one entry, listed as merged.
def invoices():
    def invoice(g_ar, g_tax, g_sales, n, total, refs):
        tax = total / 11
        g_ar.append((d(12), RI, "Invoice: Oak Hall", refs[0], total, f"{TAX}, {SALES}"))
        g_tax.append((d(12), RI, "Invoice: Oak Hall", refs[1], -tax, AR))
        g_sales.append((d(12), RI, "Invoice: Oak Hall", refs[2], -(total - tax), AR))
    for name, specs in (
        ("gl-two-different-invoices.xlsx", [(110, ("INV-1", "INV-1", "INV-1")), (220, ("INV-2", "INV-2", "INV-2"))]),
        ("gl-two-identical-invoices.xlsx", [(110, ("INV-1", "INV-1", "INV-1")), (110, ("INV-1", "INV-1", "INV-1"))]),
        ("gl-two-invoices-merged.xlsx", [(110, ("A-1", "T-1", "S-1")), (220, ("A-2", "T-2", "S-2"))]),
    ):
        a, t, sl = [], [], []
        for n, (total, refs) in enumerate(specs):
            invoice(a, t, sl, n, D(total), refs)
        g = Ledger()
        g.account(AR, 0, a)
        g.account(TAX, 0, t)
        g.account(SALES, 0, sl)
        g.finish(name)


# (z) Two invoices the same day (330.00 and 440.00) whose References do not split them into balancing parts: each
# receivable and revenue line carries its invoice number, but both tax lines carry one shared tax reference. By
# Reference the groups net to 30.00, 40.00 and -70.00, none to zero, so nothing is guessed: one entry, listed as merged.
def invoices_shared_tax_reference():
    a, t, sl = [], [], []
    for total, ref in ((D(330), "INV-7301"), (D(440), "INV-7302")):
        tax = total / 11
        a.append((d(18), RI, "Invoice: Birch Lane Florist", ref, total, f"{TAX}, {SALES}"))
        t.append((d(18), RI, "Invoice: Birch Lane Florist", "TAX-NOV-18", -tax, AR))
        sl.append((d(18), RI, "Invoice: Birch Lane Florist", ref, -(total - tax), AR))
    g = Ledger()
    g.account(AR, 0, a)
    g.account(TAX, 0, t)
    g.account(SALES, 0, sl)
    g.finish("gl-two-invoices-shared-tax-reference.xlsx")


# (u) A split payment plus a stray bank line whose receivable side is missing: bank 100.00 and 50.00 against receivable
# 60.00 and 40.00. Exactly one set nets to zero (100 - 60 - 40): one entry of three lines; the 50.00 is one-sided.
def split_plus_stray():
    g = Ledger()
    g.account(BANK, 1000, [(d(13), RP, "Payment: Dune Framers", "INV-9501", 100, AR),
                           (d(13), RP, "Payment: Dune Framers", "INV-9502", 50, AR)])
    g.account(AR, 500, [(d(13), RP, "Payment: Dune Framers", "Dune order, part 1", -60, BANK),
                        (d(13), RP, "Payment: Dune Framers", "Dune order, part 2", -40, BANK)])
    g.finish("gl-split-plus-stray.xlsx")


# (v) Two sets net to zero (100 - 60 - 40 and 70 - 50 - 20) and a stray 5.00: no guess, all seven lines one-sided.
def split_plus_stray_ambiguous():
    g = Ledger()
    g.account(BANK, 1000, [(d(13), RP, "Payment: Dune Framers", "INV-9601", 100, AR),
                           (d(13), RP, "Payment: Dune Framers", "INV-9602", 70, AR),
                           (d(13), RP, "Payment: Dune Framers", "INV-9603", 5, AR)])
    g.account(AR, 500, [(d(13), RP, "Payment: Dune Framers", "Dune order, part 1", -60, BANK),
                        (d(13), RP, "Payment: Dune Framers", "Dune order, part 2", -40, BANK),
                        (d(13), RP, "Payment: Dune Framers", "Dune order, part 3", -50, BANK),
                        (d(13), RP, "Payment: Dune Framers", "Dune order, part 4", -20, BANK)])
    g.finish("gl-split-plus-stray-ambiguous.xlsx")


# (w) The 12-line limit of the search: bank 100.00 against eleven receivable lines of 8.00 (12 lines, no set nets to
# zero, every side in the file: refused) and against twelve (13 lines, over the limit: no guess, one-sided, reads).
def subset_limit():
    for name, n in (("gl-twelve-lines-unbalanced.xlsx", 11), ("gl-thirteen-lines-unbalanced.xlsx", 12)):
        g = Ledger()
        g.account(BANK, 1000, [(d(13), RP, "Payment: Dune Framers", "INV-9701", 100, AR)])
        g.account(AR, 500, [(d(13), RP, "Payment: Dune Framers", f"Dune order {i}", -8, BANK) for i in range(n)])
        g.finish(name)


# (x) A SUM Total whose range stops a row short of the account's lines: refused, naming the account, the formula and
# the rows it should cover.
def gl_sum_contradicts():
    g = Ledger()
    # The bank's lines are rows 8 and 9; its debit Total sums row 8 only.
    g.account(BANK, 1000, [(d(4), "Receive Money", "Market stall takings", "MS-1", 200, SALES),
                           (d(6), "Receive Money", "Market stall takings", "MS-2", 50, SALES)], sum_to=8)
    g.account(SALES, 0, [(d(4), "Receive Money", "Market stall takings", "MS-1", -200, BANK),
                         (d(6), "Receive Money", "Market stall takings", "MS-2", -50, BANK)])
    g.finish("gl-sum-contradicts.xlsx")


# (y) A line dated 2 December 2026 under a title whose period is November: refused, naming the row and the period.
def outside_period():
    g = Ledger()
    g.account(BANK, 1000, [((2026, 12, 2), "Receive Money", "Market stall takings", "MS-1", 200, SALES)])
    g.account(SALES, 0, [((2026, 12, 2), "Receive Money", "Market stall takings", "MS-1", -200, BANK)])
    g.finish("gl-outside-period.xlsx")


for make in (all_row_kinds, formula_total_no_cache, one_sided, closing_disagrees, closing_formula, opening_not_stated,
             running_balance, identical_payments, split_payment,
             two_split_payments, text_date, account_transactions, invoice_unbalanced, pair_unbalanced, no_opening_row,
             related_lower_case, line_formulas, date_formula, only_no_transactions, uncoded_heading, invoices,
             split_plus_stray, split_plus_stray_ambiguous, subset_limit, gl_sum_contradicts, outside_period,
             invoices_shared_tax_reference):
    make()

# The same report with the debit Total hand-edited to stop a row short of the account's lines (rows 9 to 11).
account_transactions("account-transactions-sum-contradicts.xlsx", debit_to=10)
