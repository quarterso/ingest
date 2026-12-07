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
    if isinstance(value, str):
        if value not in strings:
            strings.append(value)
        return f'<c r="{ref}" t="s"><v>{strings.index(value)}</v></c>'
    return f'<c r="{ref}"><v>{value}</v></c>'


def write(name, rows):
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
        "xl/workbook.xml": f'<?xml version="1.0" encoding="UTF-8"?><workbook xmlns="{M}" xmlns:r="{R}"><sheets><sheet '
        'name="Report" sheetId="1" r:id="rId1"/></sheets></workbook>',
        "xl/_rels/workbook.xml.rels": '<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.'
        f'openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{R}/worksheet" Target="worksheets/'
        f'sheet1.xml"/><Relationship Id="rId2" Type="{R}/sharedStrings" Target="sharedStrings.xml"/></Relationships>',
        "xl/sharedStrings.xml": f'<?xml version="1.0" encoding="UTF-8"?><sst xmlns="{M}" count="{len(strings)}">{sst}</sst>',
        "xl/worksheets/sheet1.xml": sheet,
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
