#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Write the made-up .xlsx test workbooks next to this file. Standard library only; run it to regenerate them.

Every name, amount and date is invented. The parts are the minimum Excel itself writes and reads: content types, the
package and workbook relationships, the workbook, styles (a date format), shared strings and sheets.
"""

import zipfile
from datetime import date
from pathlib import Path
from xml.sax.saxutils import escape

HERE = Path(__file__).resolve().parent
M = "http://schemas.openxmlformats.org/spreadsheetml/2006/main"
R = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
FIXED = (2026, 12, 1, 0, 0, 0)  # every entry's timestamp, so the files are byte for byte reproducible


def serial(d, date1904=False):
    base = date(1904, 1, 1) if date1904 else date(1899, 12, 30)
    return (d - base).days


def cell(ref, value, strings):
    """A cell: str -> shared string, ('inline', s) -> inline string, ('date', d) -> styled serial, bool, or number."""
    if isinstance(value, tuple) and value[0] == "inline":
        return f'<c r="{ref}" t="inlineStr"><is><t>{escape(value[1])}</t></is></c>'
    if isinstance(value, tuple) and value[0] == "formula":  # a formula with no cached value, as scripts write them
        return f'<c r="{ref}"><f>{escape(value[1])}</f></c>'
    if isinstance(value, tuple) and value[0] == "error":  # an error result such as #DIV/0!
        return f'<c r="{ref}" t="e"><v>{escape(value[1])}</v></c>'
    if isinstance(value, tuple) and value[0] == "date":
        return f'<c r="{ref}" s="1"><v>{value[1]}</v></c>'
    if isinstance(value, bool):
        return f'<c r="{ref}" t="b"><v>{int(value)}</v></c>'
    if isinstance(value, str):
        if value not in strings:
            strings.append(value)
        return f'<c r="{ref}" t="s"><v>{strings.index(value)}</v></c>'
    return f'<c r="{ref}"><v>{value!r}</v></c>'


def sheet_xml(rows, strings):
    out = []
    for r, values in rows:
        cells = "".join(cell(f"{chr(65 + i)}{r}", v, strings) for i, v in enumerate(values) if v is not None)
        out.append(f'<row r="{r}">{cells}</row>')
    return f'<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="{M}"><sheetData>{"".join(out)}</sheetData></worksheet>'


def write(name, sheets, date1904=False, encrypted_flag=False):
    strings = []
    parts = {}
    for i, (_, rows) in enumerate(sheets, start=1):
        parts[f"xl/worksheets/sheet{i}.xml"] = sheet_xml(rows, strings)
    sheet_list = "".join(f'<sheet name="{escape(n)}" sheetId="{i}" r:id="rId{i}"/>' for i, (n, _) in enumerate(sheets, 1))
    pr = '<workbookPr date1904="1"/>' if date1904 else ""
    parts["xl/workbook.xml"] = f'<?xml version="1.0" encoding="UTF-8"?><workbook xmlns="{M}" xmlns:r="{R}">{pr}<sheets>{sheet_list}</sheets></workbook>'
    rels = "".join(
        f'<Relationship Id="rId{i}" Type="{R}/worksheet" Target="worksheets/sheet{i}.xml"/>' for i in range(1, len(sheets) + 1)
    )
    n = len(sheets)
    rels += f'<Relationship Id="rId{n + 1}" Type="{R}/styles" Target="styles.xml"/>'
    rels += f'<Relationship Id="rId{n + 2}" Type="{R}/sharedStrings" Target="sharedStrings.xml"/>'
    parts["xl/_rels/workbook.xml.rels"] = f'<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{rels}</Relationships>'
    parts["xl/styles.xml"] = (
        f'<?xml version="1.0" encoding="UTF-8"?><styleSheet xmlns="{M}">'
        '<numFmts count="1"><numFmt numFmtId="164" formatCode="mm/dd/yyyy"/></numFmts>'
        '<cellXfs count="2"><xf numFmtId="0"/><xf numFmtId="164" applyNumberFormat="1"/></cellXfs></styleSheet>'
    )
    sst = "".join(f"<si><t>{escape(s)}</t></si>" for s in strings)
    parts["xl/sharedStrings.xml"] = f'<?xml version="1.0" encoding="UTF-8"?><sst xmlns="{M}" count="{len(strings)}">{sst}</sst>'
    parts["[Content_Types].xml"] = (
        '<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">'
        '<Default Extension="xml" ContentType="application/xml"/>'
        '<Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/></Types>'
    )
    with zipfile.ZipFile(HERE / name, "w", zipfile.ZIP_DEFLATED) as z:
        for part, text in parts.items():
            info = zipfile.ZipInfo(part, date_time=FIXED)
            info.compress_type = zipfile.ZIP_DEFLATED
            z.writestr(info, text)
    if encrypted_flag:
        # zipfile writes the flag bits itself, so set bit 0 (encrypted) in every local and central header afterwards.
        raw = bytearray((HERE / name).read_bytes())
        for sig, at in ((b"PK\x03\x04", 6), (b"PK\x01\x02", 8)):
            i = raw.find(sig)
            while i != -1:
                raw[i + at] |= 1
                i = raw.find(sig, i + 4)
        (HERE / name).write_bytes(bytes(raw))


d = lambda y, m, dd, s=False: ("date", serial(date(y, m, dd), s))  # noqa: E731

write(
    "statement.xlsx",
    [
        (
            "Statement",
            [
                (1, ["Date", "Description", "Amount"]),
                (2, [d(2026, 11, 2), "STRIPE TRANSFER, PAYOUT", 1748.6]),
                (3, [d(2026, 11, 3), ("inline", 'TRANSFER "PO-2"'), 920.15]),
                (5, [d(2026, 11, 6), "PAPER LANTERN SUPPLY", -84.2]),
                (6, [d(2026, 11, 30), "MONTHLY ACCOUNT FEE", -12]),
                (7, [None, "reconciled", True]),
            ],
        )
    ],
)
write(
    "card-positive.xlsx",
    [
        (
            "Transactions",
            [
                (1, ["Transaction Date", "Post Date", "Description", "Category", "Type", "Amount"]),
                (2, [d(2026, 11, 1), d(2026, 11, 2), "MEALKIT WEEKLY", "Shopping", "Sale", 62.99]),
                (3, [d(2026, 11, 3), d(2026, 11, 4), "STREAMFLIX EXAMPLE", "Entertainment", "Sale", 15.99]),
                (4, [d(2026, 11, 6), d(2026, 11, 7), "CLOUDBOX STORAGE", "Shopping", "Return", -2.99]),
            ],
        )
    ],
)
write(
    "formula-no-value.xlsx",
    [("Sheet1", [(1, ["Date", "Description", "Debit", "Amount"]), (7, [d(2026, 11, 2), "TOTAL", 12, ("formula", "SUM(C2:C6)")])])],
)
write(
    "error-amount.xlsx",
    [("Sheet1", [(1, ["Date", "Description", "Amount"]), (2, [d(2026, 11, 2), "SPLIT FEE", ("error", "#DIV/0!")])])],
)
write("date1904.xlsx", [("Sheet1", [(1, ["Date", "Amount"]), (2, [d(2026, 11, 2, True), 10])])], date1904=True)
write("two-sheets.xlsx", [("November", [(1, ["Date", "Amount"])]), ("Notes", [(1, ["x"])])])
write("password.xlsx", [("Sheet1", [(1, ["Date", "Amount"])])], encrypted_flag=True)
with zipfile.ZipFile(HERE / "not-a-workbook.zip", "w") as z:
    z.writestr(zipfile.ZipInfo("statement.csv", date_time=FIXED), "Date,Amount\n2026-11-02,1.00\n")
