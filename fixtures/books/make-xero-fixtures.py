#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Write the invented Xero workbooks in fixtures/books. Standard library only; run it to regenerate them.

Each workbook copies the layout of a Xero US report as Xero exports it (title rows, header, account and total rows,
SUM formulas marked ca="1" with 0 saved as their value), with every name, code and amount made up. No vendor file is
read or copied. The files are byte for byte reproducible.
"""

import zipfile
from pathlib import Path
from xml.sax.saxutils import escape

HERE = Path(__file__).resolve().parent
M = "http://schemas.openxmlformats.org/spreadsheetml/2006/main"
R = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
FIXED = (2026, 12, 1, 0, 0, 0)


def col(i):
    out = ""
    i += 1
    while i:
        i, r = divmod(i - 1, 26)
        out = chr(65 + r) + out
    return out


def cell(ref, value, strings):
    """str -> shared string; ("sum", "SUM(D6:D9)") -> a formula Xero marks to calculate, saved as 0; number."""
    if isinstance(value, tuple) and value[0] == "sum":
        return f'<c r="{ref}"><f ca="1">{escape(value[1])}</f><v>0</v></c>'
    if isinstance(value, tuple) and value[0] == "day":  # an Excel day number in a date format, as Xero writes dates
        return f'<c r="{ref}" s="1"><v>{value[1]}</v></c>'
    if isinstance(value, str):
        if value not in strings:
            strings.append(value)
        return f'<c r="{ref}" t="s"><v>{strings.index(value)}</v></c>'
    return f'<c r="{ref}"><v>{value}</v></c>'


def write(name, rows, date1904=False):
    strings = []
    out = []
    for r, values in rows:
        cells = "".join(cell(f"{col(i)}{r}", v, strings) for i, v in enumerate(values) if v is not None)
        out.append(f'<row r="{r}">{cells}</row>')
    sheet = f'<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="{M}"><sheetData>{"".join(out)}</sheetData></worksheet>'
    sst = "".join(f"<si><t>{escape(s)}</t></si>" for s in strings)
    parts = {
        "[Content_Types].xml": '<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/'
        'package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/'
        'workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/></Types>',
        "xl/workbook.xml": f'<?xml version="1.0" encoding="UTF-8"?><workbook xmlns="{M}" xmlns:r="{R}">'
        + ('<workbookPr date1904="1"/>' if date1904 else "")
        + '<sheets><sheet '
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


# A US trial balance: year-to-date debit and credit, and a comparison column for a past day that is never read.
TB = [
    ("091", "Operating Account", "Bank", None, 120.40, 2210.15),
    ("121", "Trade Debtors", "Current Asset", 4810.00, None, 0),
    ("151", "Studio Fittings", "Fixed Asset", 2300.00, None, 0),
    ("161", "Fittings Depreciation", "Fixed Asset", None, 410.00, 0),
    ("201", "Trade Creditors", "Current Liability", None, 3150.25, -50.00),
    ("221", "Sales Tax", "Current Liability", None, 615.30, -88.10),
    ("321", "Retained Earnings", "Equity", None, 940.00, 0),
    ("401", "Studio Sales", "Revenue", None, 18420.00, -900.00),
    ("501", "Materials", "Direct Costs", 2875.00, None, 0),
    ("610", "Advertising", "Expense", 1290.95, None, 0),
    ("640", "Rent", "Expense", 6000.00, None, 0),
    ("668", "Wages", "Expense", 6380.00, None, -1172.05),
]
first, last = 6, 5 + len(TB)
write(
    "xero-us-trial-balance.xlsx",
    [
        (1, ["Trial Balance", "", "", "", "", ""]),
        (2, ["Example Gardens Co. (US)", "", "", "", "", ""]),
        (3, ["As of December 31, 2026", "", "", "", "", ""]),
        (5, ["Account Code", "Account", "Account Type", "Debit - Year to date", "Credit - Year to date", "Dec 31, 2025"]),
        *[(first + i, [c, n, t, dr, cr, cmp]) for i, (c, n, t, dr, cr, cmp) in enumerate(TB)],
        (
            last + 1,
            ["Total", "", "", ("sum", f"SUM(D{first}:D{last})"), ("sum", f"SUM(E{first}:E{last})"),
             ("sum", f"SUM(F{first}:F{last})")],
        ),
    ],
)


# Account Transactions: each account's lines for a period, headed "091 - Operating Account". Balance-sheet accounts
# open with an Opening Balance row and end with a Closing Balance row; income and expense accounts have neither. Dates
# are Excel day numbers in a date format (46301 is 2026-10-06), as Xero writes them. Planted for the pairing rule: an exact pair (rent),
# two more exact pairs, a decoy with the same reference and amount but another related account (Birch Studio in
# Trade Debtors), and two identical payments that could both pair with one receipt (Alder Pottery), so none pairs.
def at_rows(shift=0):
    rows = [
        (1, ["Account Transactions"]),
        (2, ["Example Gardens Co. (US)"]),
        (3, ["For the period October 1, 2026 to December 31, 2026"]),
        (5, ["Date", "Contact", "Description", "Reference", "Gross", "Debit", "Credit", "Running Balance",
             "Related account"]),
    ]
    totals = []
    r = 7

    def account(heading, opening, lines, closing):
        nonlocal r
        rows.append((r, [heading, "", "", "", "", "", "", "", ""]))
        r += 1
        prev = None
        if opening is not None:
            dr, cr = (opening, 0) if opening >= 0 else (0, -opening)
            rows.append((r, ["Opening Balance", "", "", "", 0, dr, cr, ("sum", f"(F{r} - G{r})"), ""]))
            prev, r = r, r + 1
        first = r
        for day, contact, desc, ref, amount, related in lines:
            dr, cr = (amount, 0) if amount >= 0 else (0, -amount)
            if day is None:
                rows.append((r, ["", "", desc, "", 0, 0, 0, ("sum", f"(H{prev} + F{r}) - G{r}"), ""]))
            else:
                bal = ("sum", f"(H{prev} + F{r}) - G{r}") if prev else ("sum", f"(F{r} - G{r})")
                rows.append((r, [("day", day - shift), contact, desc, ref, amount, dr, cr, bal, related]))
            prev, r = r, r + 1
        last = r - 1
        if last == first:
            cells = [("sum", f"{c}{first}") for c in "EFGH"]
        else:
            cells = [("sum", f"SUM({c}{first}:{c}{last})") for c in "EFG"] + [("sum", f"H{last}")]
        rows.append((r, [f"Total {heading}", "", "", "", *cells, ""]))
        totals.append(r)
        r += 1
        if closing is not None:
            dr, cr = (closing, 0) if closing >= 0 else (0, -closing)
            rows.append((r, ["Closing Balance", "", "", "", 0, dr, cr, ("sum", f"H{last}"), ""]))
            r += 1
        r += 1  # a blank row between accounts

    op, td, sales, rent = "091 - Operating Account", "121 - Trade Debtors", "401 - Studio Sales", "640 - Rent"
    account(op, 5000.00, [
        (46301, "Harbor Lane Properties", "Payment: Harbor Lane Properties", "CHK101", -1200.00, rent),
        (46302, "Alder Pottery", "Payment: Alder Pottery", "INV-0101", 300.00, td),
        (46302, "Alder Pottery", "Payment: Alder Pottery", "INV-0101", 300.00, td),
        (46303, "Birch Studio", "Cash sale", "INV-0102", 450.00, sales),
        (46305, "Cedar Florist", "Payment: Cedar Florist", "INV-0103", 200.00, td),
    ], 5050.00)
    account(td, 800.00, [
        (46302, "Alder Pottery", "Payment: Alder Pottery", "INV-0101", -300.00, op),
        (46303, "Birch Studio", "Payment: Birch Studio", "INV-0102", -450.00, op),
        (46305, "Cedar Florist", "Payment: Cedar Florist", "INV-0103", -200.00, op),
        (46310, "Dune Cafe", "Invoice INV-0110", "INV-0110", 330.00, sales),
    ], 180.00)
    account("255 - Historical Adjustment", -900.00, [(None, "", "No transactions within this period", "", 0, "")],
            -900.00)
    account(sales, None, [
        (46303, "Birch Studio", "Cash sale", "INV-0102", -450.00, op),
        (46310, "Dune Cafe", "Invoice INV-0110", "INV-0110", -330.00, td),
    ], None)
    account(rent, None, [(46301, "Harbor Lane Properties", "Rent October", "CHK101", 1200.00, op)], None)
    rows.append((r, ["Total", "", "", "", *[("sum", "SUM(" + ",".join(f"{c}{t}" for t in totals) + ")") for c in "EFGH"],
                     ""]))
    return rows


write("xero-account-transactions.xlsx", at_rows())
# The same report from a workbook in the 1904 date system: each day number is 1462 smaller for the same day.
write("xero-account-transactions-1904.xlsx", at_rows(1462), date1904=True)
