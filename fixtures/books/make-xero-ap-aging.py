#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Write fixtures/books/xero-ap-aging-summary.xlsx: an invented Xero US Accounts Payable Aging Summary.

The layout is Xero's: title rows, a header, an Aged Payables section row, a vendor row each, the section's Total Aged
Payables row of SUM formulas, the report's Total row naming that row (=B16), and a Percentage of total row. Xero marks
each formula to be calculated and saves 0 as its value. Every name and amount is made up; no vendor file is read or
copied. Standard library only; the file is byte for byte reproducible.
"""

import zipfile
from pathlib import Path
from xml.sax.saxutils import escape

HERE = Path(__file__).resolve().parent
M = "http://schemas.openxmlformats.org/spreadsheetml/2006/main"
R = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
FIXED = (2026, 12, 1, 0, 0, 0)


def cell(ref, value, strings):
    if isinstance(value, tuple):  # a formula Xero marks to calculate, saved as 0
        return f'<c r="{ref}"><f ca="1">{escape(value[1])}</f><v>0</v></c>'
    if isinstance(value, str):
        if value not in strings:
            strings.append(value)
        return f'<c r="{ref}" t="s"><v>{strings.index(value)}</v></c>'
    return f'<c r="{ref}"><v>{value}</v></c>'


def write(name, rows):
    strings, out = [], []
    for r, values in rows:
        cells = "".join(cell(f"{chr(65 + i)}{r}", v, strings) for i, v in enumerate(values) if v is not None)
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


VENDORS = [
    ("Alder Office Furniture", 0, 980.00, 0, 0, 980.00),
    ("Bramble Courier", 0, 75.50, 0, 0, 75.50),
    ("City Waste Removal", 0, 0, 0, 212.40, 212.40),
    ("Dune Print Shop", 0, 1450.00, 600.00, 0, 2050.00),
    ("Elm Tax Office", 310.25, 0, 0, 0, 310.25),
    ("Fern Utilities", 0, 88.90, 0, 0, 88.90),
    # A vendor owing us: a debit balance, negative on its own row.
    ("Grove Supplies", -40.00, 0, 0, 0, -40.00),
]
first, last = 9, 8 + len(VENDORS)
section, total = last + 1, last + 3
blank = ["", "", "", "", ""]
write(
    "xero-ap-aging-summary.xlsx",
    [
        (1, ["Accounts Payable Aging Summary", *blank]),
        (2, ["Example Gardens Co. (US)", *blank]),
        (3, ["As of December 31, 2026", *blank]),
        (4, ["Aging by due date", *blank]),
        (5, []),
        (6, ["Contact", "1 - 30 Days", "31 - 60 Days", "61 - 90 Days", "Older", "Total"]),
        (7, []),
        (8, ["Aged Payables", *blank]),
        *[(first + i, list(v)) for i, v in enumerate(VENDORS)],
        (section, ["Total Aged Payables", *[("f", f"SUM({c}{first}:{c}{last})") for c in "BCDEF"]]),
        (section + 1, []),
        (total, ["Total", *[("f", f"{c}{section}") for c in "BCDEF"]]),
        (total + 1, []),
        (
            total + 2,
            ["Percentage of total", *[("f", f"({c}{section} / SUM(B{section}:E{section}))") for c in "BCDE"],
             ("f", f"(F{section} / F{section})")],
        ),
    ],
)
