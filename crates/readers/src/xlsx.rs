//! An Excel workbook (.xlsx) read as the CSV it would save as, so every CSV reader reads it.
//!
//! The one visible sheet is written out row for row: CSV line N is the sheet's row N, so a record cites the row a
//! person sees in Excel. Text comes from the shared strings or the cell itself; a number is written with the 15
//! significant digits Excel keeps; a number in a date format is written as an ISO date (the 1900 and 1904 date systems
//! both); TRUE and FALSE stay words. A formula marked to be calculated is written as its formula, as =SUM(B7:B12),
//! never as the stale value saved with it. A workbook with more than one visible sheet is refused with the sheet
//! names, never read as its first sheet. Encrypted, ZIP64 and oversized workbooks are refused. The zip is read here, with deflate
//! from `miniz_oxide` and a cap on every entry, so a small file cannot expand without limit. The XML goes through
//! roxmltree, which refuses DTDs.

use std::collections::HashMap;

use roxmltree::{Document, Node};
use time::{Date, Duration, Month};

/// The most any one part of a workbook may expand to.
const ENTRY_LIMIT: usize = 64 * 1024 * 1024;
/// The most all the parts read may expand to together.
const TOTAL_LIMIT: usize = 192 * 1024 * 1024;
/// Rows and columns past these are refused rather than written out.
const MAX_ROWS: u32 = 1_048_576;
const MAX_COLS: u32 = 16_384;

/// A sheet's rows: (row number, its non-empty cells as (column, text)).
type Rows = Vec<(u32, Vec<(u32, String)>)>;

const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const RELS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

/// The workbook as CSV bytes, `Ok(None)` when the bytes are not an Excel workbook (not a zip, or a zip with no
/// `xl/workbook.xml`), and an error naming what to do when it is a workbook that cannot be read.
pub fn to_csv(bytes: &[u8]) -> Result<Option<Vec<u8>>, String> {
    if !bytes.starts_with(b"PK\x03\x04") {
        return Ok(None);
    }
    let Ok(zip) = Zip::open(bytes) else {
        return Ok(None);
    };
    if !zip.has("xl/workbook.xml") {
        return Ok(None);
    }
    let mut budget = TOTAL_LIMIT;
    let workbook = zip.text("xl/workbook.xml", &mut budget)?;
    let rels = zip.text("xl/_rels/workbook.xml.rels", &mut budget)?;
    let (sheet_name, target, date1904) = one_sheet(&workbook, &rels)?;
    let strings = if zip.has("xl/sharedStrings.xml") {
        shared_strings(&zip.text("xl/sharedStrings.xml", &mut budget)?)?
    } else {
        Vec::new()
    };
    let dates = if zip.has("xl/styles.xml") {
        date_styles(&zip.text("xl/styles.xml", &mut budget)?)?
    } else {
        Vec::new()
    };
    let sheet = zip
        .text(&target, &mut budget)
        .map_err(|e| format!("sheet {sheet_name:?}: {e}"))?;
    let named = |e: String| format!("sheet {sheet_name:?}: {e}");
    // Xero's ledger exports are read with every formula written as its formula, whatever value it saved (or none):
    // a formula is never a stated figure, so the ledger reader must be able to tell it from a typed number.
    if sheet.contains("Related account") || strings.iter().any(|s| s == "Related account") {
        let rows = sheet_rows_with(&sheet, &strings, &dates, date1904, true).map_err(named)?;
        if xero_ledger_head(&rows) {
            return Ok(Some(write_csv(&rows)));
        }
    }
    let rows = sheet_rows(&sheet, &strings, &dates, date1904).map_err(named)?;
    Ok(Some(write_csv(&rows)))
}

/// The header rows of Xero's General Ledger Detail and Account Transactions reports, in order, lower case.
const XERO_LEDGER_HEADS: [&[&str]; 2] = [
    &[
        "date",
        "source",
        "description",
        "reference",
        "debit",
        "credit",
        "running balance",
        "related account",
    ],
    &[
        "date",
        "contact",
        "description",
        "reference",
        "gross",
        "debit",
        "credit",
        "running balance",
        "related account",
    ],
];

/// Whether one of the first rows is the exact header of a Xero ledger export.
fn xero_ledger_head(rows: &Rows) -> bool {
    rows.iter().take(12).any(|(_, cells)| {
        let names: Vec<String> = cells.iter().map(|(_, t)| t.trim().to_lowercase()).collect();
        XERO_LEDGER_HEADS.iter().any(|h| names == *h)
    })
}

// --- the zip container ------------------------------------------------------------------------------------------

struct Entry {
    method: u16,
    flags: u16,
    compressed: usize,
    size: usize,
    local: usize,
}

struct Zip<'a> {
    bytes: &'a [u8],
    entries: HashMap<String, Entry>,
}

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

impl<'a> Zip<'a> {
    fn open(bytes: &'a [u8]) -> Result<Zip<'a>, String> {
        let bad = || {
            "the workbook's zip directory is damaged; open it in Excel and save it again"
                .to_string()
        };
        // The end of central directory record sits in the last 22 + 65535 bytes.
        let from = bytes.len().saturating_sub(22 + 65_535);
        let eocd = (from..bytes.len().saturating_sub(21))
            .rev()
            .find(|&i| u32_at(bytes, i) == Some(0x0605_4b50))
            .ok_or_else(bad)?;
        let count = usize::from(u16_at(bytes, eocd + 10).ok_or_else(bad)?);
        let start = u32_at(bytes, eocd + 16).ok_or_else(bad)?;
        if start == u32::MAX || count == usize::from(u16::MAX) {
            return Err("the workbook is too large (ZIP64); save it as CSV (UTF-8) instead".into());
        }
        let mut at = start as usize;
        let mut entries = HashMap::new();
        for _ in 0..count {
            if u32_at(bytes, at) != Some(0x0201_4b50) {
                return Err(bad());
            }
            let flags = u16_at(bytes, at + 8).ok_or_else(bad)?;
            let method = u16_at(bytes, at + 10).ok_or_else(bad)?;
            let compressed = u32_at(bytes, at + 20).ok_or_else(bad)?;
            let size = u32_at(bytes, at + 24).ok_or_else(bad)?;
            let name_len = usize::from(u16_at(bytes, at + 28).ok_or_else(bad)?);
            let extra_len = usize::from(u16_at(bytes, at + 30).ok_or_else(bad)?);
            let comment_len = usize::from(u16_at(bytes, at + 32).ok_or_else(bad)?);
            let local = u32_at(bytes, at + 42).ok_or_else(bad)?;
            if compressed == u32::MAX || size == u32::MAX || local == u32::MAX {
                return Err(
                    "the workbook is too large (ZIP64); save it as CSV (UTF-8) instead".into(),
                );
            }
            let name = bytes.get(at + 46..at + 46 + name_len).ok_or_else(bad)?;
            let name = String::from_utf8_lossy(name)
                .trim_start_matches('/')
                .to_string();
            entries.insert(
                name,
                Entry {
                    method,
                    flags,
                    compressed: compressed as usize,
                    size: size as usize,
                    local: local as usize,
                },
            );
            at += 46 + name_len + extra_len + comment_len;
        }
        Ok(Zip { bytes, entries })
    }

    fn has(&self, name: &str) -> bool {
        self.entries.contains_key(name)
    }

    fn read(&self, name: &str, budget: &mut usize) -> Result<Vec<u8>, String> {
        let bad =
            || format!("the workbook part {name} is damaged; open it in Excel and save it again");
        let e = self
            .entries
            .get(name)
            .ok_or_else(|| format!("the workbook has no {name}"))?;
        if e.flags & 1 != 0 {
            return Err(
                "the workbook is password protected; remove the password and save it again".into(),
            );
        }
        if e.size > ENTRY_LIMIT || e.size > *budget {
            return Err(format!(
                "the workbook part {name} is too large to read; save the sheet as CSV (UTF-8)"
            ));
        }
        if u32_at(self.bytes, e.local) != Some(0x0403_4b50) {
            return Err(bad());
        }
        let name_len = usize::from(u16_at(self.bytes, e.local + 26).ok_or_else(bad)?);
        let extra_len = usize::from(u16_at(self.bytes, e.local + 28).ok_or_else(bad)?);
        let data_at = e.local + 30 + name_len + extra_len;
        let data = self
            .bytes
            .get(data_at..data_at + e.compressed)
            .ok_or_else(bad)?;
        let out = match e.method {
            0 => data.to_vec(),
            8 => miniz_oxide::inflate::decompress_to_vec_with_limit(data, e.size)
                .map_err(|_| bad())?,
            m => {
                return Err(format!(
                    "the workbook part {name} uses compression method {m}; save it again in Excel"
                ));
            }
        };
        if out.len() != e.size {
            return Err(bad());
        }
        *budget -= out.len();
        Ok(out)
    }

    fn text(&self, name: &str, budget: &mut usize) -> Result<String, String> {
        String::from_utf8(self.read(name, budget)?)
            .map_err(|_| format!("the workbook part {name} is not UTF-8 XML"))
    }
}

// --- the workbook, its strings and its date formats ---------------------------------------------------------------

fn xml(text: &str) -> Result<Document<'_>, String> {
    Document::parse(text)
        .map_err(|e| format!("the workbook XML could not be read ({e}); save it again in Excel"))
}

fn is(n: Node, name: &str) -> bool {
    n.is_element() && n.tag_name().name() == name
}

/// The one visible sheet: its name, its part's path, and whether the workbook counts dates from 1904.
fn one_sheet(workbook: &str, rels: &str) -> Result<(String, String, bool), String> {
    let wb = xml(workbook)?;
    let date1904 = wb
        .descendants()
        .find(|n| is(*n, "workbookPr"))
        .and_then(|n| n.attribute("date1904"))
        .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
    let visible: Vec<(String, String)> = wb
        .descendants()
        .filter(|n| is(*n, "sheet") && n.tag_name().namespace() == Some(MAIN))
        .filter(|n| n.attribute("state").is_none_or(|s| s == "visible"))
        .map(|n| {
            (
                n.attribute("name").unwrap_or("").to_string(),
                n.attribute((RELS, "id")).unwrap_or("").to_string(),
            )
        })
        .collect();
    match visible.len() {
        0 => return Err("the workbook has no visible sheet".into()),
        1 => {}
        _ => {
            let names: Vec<String> = visible.iter().map(|(n, _)| format!("{n:?}")).collect();
            return Err(format!(
                "the workbook has {} sheets ({}); save the sheet to read as its own workbook or as CSV (UTF-8)",
                visible.len(),
                names.join(", ")
            ));
        }
    }
    let (name, id) = visible.into_iter().next().unwrap_or_default();
    let rels = xml(rels)?;
    let target = rels
        .descendants()
        .find(|n| is(*n, "Relationship") && n.attribute("Id") == Some(id.as_str()))
        .and_then(|n| n.attribute("Target"))
        .ok_or_else(|| format!("sheet {name:?} has no part in the workbook"))?;
    let path = match target.strip_prefix('/') {
        Some(abs) => abs.to_string(),
        None => format!("xl/{target}"),
    };
    Ok((name, path, date1904))
}

/// All text under a node's `t` elements, skipping phonetic runs.
fn text_of(n: Node) -> String {
    let mut out = String::new();
    for d in n.descendants() {
        if is(d, "t") && !d.ancestors().any(|a| is(a, "rPh")) {
            out.push_str(d.text().unwrap_or(""));
        }
    }
    out
}

fn shared_strings(text: &str) -> Result<Vec<String>, String> {
    let doc = xml(text)?;
    Ok(doc
        .root_element()
        .children()
        .filter(|n| is(*n, "si"))
        .map(text_of)
        .collect())
}

/// For each cell style (its index in `cellXfs`), whether its number format shows a date.
fn date_styles(text: &str) -> Result<Vec<bool>, String> {
    let doc = xml(text)?;
    let custom: HashMap<u32, String> = doc
        .descendants()
        .filter(|n| is(*n, "numFmt"))
        .filter_map(|n| {
            Some((
                n.attribute("numFmtId")?.parse().ok()?,
                n.attribute("formatCode")?.to_string(),
            ))
        })
        .collect();
    let Some(xfs) = doc.descendants().find(|n| is(*n, "cellXfs")) else {
        return Ok(Vec::new());
    };
    Ok(xfs
        .children()
        .filter(|n| is(*n, "xf"))
        .map(|xf| {
            let id: u32 = xf
                .attribute("numFmtId")
                .and_then(|v| v.parse().ok())
                .unwrap_or(0);
            match custom.get(&id) {
                Some(code) => is_date_format(code),
                None => matches!(id, 14..=17 | 22 | 27..=36 | 50..=58),
            }
        })
        .collect())
}

/// A number format shows a date when, outside quoted text and [brackets], it has a day, month-with-year or year code.
fn is_date_format(code: &str) -> bool {
    let mut plain = String::new();
    let (mut quoted, mut bracket) = (false, false);
    for ch in code.chars() {
        match ch {
            '"' => quoted = !quoted,
            '[' if !quoted => bracket = true,
            ']' if !quoted => bracket = false,
            _ if !quoted && !bracket => plain.push(ch.to_ascii_lowercase()),
            _ => {}
        }
    }
    let section = plain.split(';').next().unwrap_or("");
    section.contains('y') || section.contains('d')
}

// --- the sheet ------------------------------------------------------------------------------------------------------

/// (column 2, row 7) to "B7".
fn a1(col: u32, row: u32) -> String {
    let mut letters = Vec::new();
    let mut n = col;
    while n > 0 {
        let rem = (n - 1) % 26;
        letters.push(char::from(b'A' + u8::try_from(rem).unwrap_or(0)));
        n = (n - 1) / 26;
    }
    letters.iter().rev().collect::<String>() + &row.to_string()
}

/// "B7" to (row 7, column 2).
fn cell_ref(r: &str) -> Option<(u32, u32)> {
    let letters: String = r.chars().take_while(char::is_ascii_alphabetic).collect();
    let row: u32 = r[letters.len()..].parse().ok()?;
    let mut col = 0u32;
    for c in letters.chars() {
        col = col
            .checked_mul(26)?
            .checked_add(u32::from(c.to_ascii_uppercase()) - u32::from('A') + 1)?;
    }
    (row >= 1 && col >= 1).then_some((row, col))
}

fn sheet_rows(
    text: &str,
    strings: &[String],
    dates: &[bool],
    date1904: bool,
) -> Result<Rows, String> {
    sheet_rows_with(text, strings, dates, date1904, false)
}

// With `formulas`, a formula cell is written as =formula whether or not it saved a value.
fn sheet_rows_with(
    text: &str,
    strings: &[String],
    dates: &[bool],
    date1904: bool,
    formulas: bool,
) -> Result<Rows, String> {
    let doc = xml(text)?;
    let Some(data) = doc.descendants().find(|n| is(*n, "sheetData")) else {
        return Ok(Vec::new());
    };
    let mut rows = Vec::new();
    let mut next_row = 1u32;
    for row in data.children().filter(|n| is(*n, "row")) {
        let r: u32 = row
            .attribute("r")
            .and_then(|v| v.parse().ok())
            .unwrap_or(next_row);
        if r > MAX_ROWS || r < next_row {
            return Err(format!("row {r} is out of order or past Excel's last row"));
        }
        next_row = r + 1;
        let mut cells = Vec::new();
        let mut next_col = 1u32;
        for c in row.children().filter(|n| is(*n, "c")) {
            let col = match c.attribute("r") {
                Some(at) => {
                    cell_ref(at)
                        .ok_or_else(|| format!("cell reference {at:?} could not be read"))?
                        .1
                }
                None => next_col,
            };
            if col > MAX_COLS || col < next_col {
                return Err(format!(
                    "row {r}: a cell is out of order or past Excel's last column"
                ));
            }
            next_col = col + 1;
            let value = cell_value(c, strings, dates, date1904, formulas)
                .map_err(|e| format!("cell {}: {e}", a1(col, r)))?;
            if !value.is_empty() {
                cells.push((col, value));
            }
        }
        rows.push((r, cells));
    }
    Ok(rows)
}

fn cell_value(
    c: Node,
    strings: &[String],
    dates: &[bool],
    date1904: bool,
    formulas: bool,
) -> Result<String, String> {
    if formulas && let Some(f) = c.children().find(|n| is(*n, "f")) {
        return Ok(format!("={}", f.text().unwrap_or("").trim()));
    }
    let cached = c.children().find(|n| is(*n, "v"));
    let v = cached.and_then(|n| n.text()).unwrap_or("");
    // A formula with no saved result (written by a script, never opened in Excel) would read as a silent blank.
    if cached.is_none() && c.children().any(|n| is(n, "f")) && c.attribute("t") != Some("inlineStr")
    {
        return Err(
            "it has a formula with no saved value; open the file in Excel and save it again".into(),
        );
    }
    // A formula marked to be calculated (ca) holds a value Excel has not worked out yet: Xero saves its report totals
    // as SUM formulas holding 0. The formula is written in place of that value, so no reader takes the 0 as an amount.
    if let Some(f) = c
        .children()
        .find(|n| is(*n, "f"))
        .filter(|f| matches!(f.attribute("ca"), Some("1" | "true")))
    {
        let text = f.text().unwrap_or("").trim();
        if text.is_empty() {
            return Err(
                "it has a formula Excel has not calculated yet; open the file in Excel and save it again".into(),
            );
        }
        return Ok(format!("={text}"));
    }
    match c.attribute("t").unwrap_or("n") {
        "s" => {
            let i: usize = v
                .trim()
                .parse()
                .map_err(|_| format!("shared string index {v:?} is not a number"))?;
            strings
                .get(i)
                .cloned()
                .ok_or_else(|| format!("shared string {i} is missing"))
        }
        "inlineStr" => Ok(c.children().find(|n| is(*n, "is")).map_or_default(text_of)),
        "str" | "e" => Ok(v.to_string()),
        "b" => Ok(if v.trim() == "1" { "TRUE" } else { "FALSE" }.to_string()),
        "d" => Ok(v.get(..10).unwrap_or(v).to_string()),
        _ if v.is_empty() => Ok(String::new()),
        _ => {
            let n: f64 = v
                .trim()
                .parse()
                .map_err(|_| format!("number {v:?} could not be read"))?;
            let style: usize = c.attribute("s").and_then(|s| s.parse().ok()).unwrap_or(0);
            if dates.get(style).copied().unwrap_or(false) {
                serial_date(n, date1904)
                    .map(|d| d.to_string())
                    .ok_or_else(|| {
                        if !date1904 && (60.0..61.0).contains(&n) {
                            "date serial 60 is Excel's 1900-02-29, a day that does not exist"
                                .to_owned()
                        } else {
                            format!("date serial {v} is out of range")
                        }
                    })
            } else {
                Ok(fifteen_digits(n))
            }
        }
    }
}

/// An Excel date serial to a date. Day 1 is 1900-01-01, or 1904-01-02 in the 1904 date system. Serial 60 in the 1900
/// system is Excel's 1900-02-29, a day that never was, so it is None rather than read as a neighbour. The time of day,
/// if any, is dropped.
fn serial_date(serial: f64, date1904: bool) -> Option<Date> {
    if !serial.is_finite() || serial < 1.0 || serial > 2_958_465.0 {
        return None;
    }
    #[allow(clippy::cast_possible_truncation)]
    let days = serial.floor() as i64;
    if !date1904 && days == 60 {
        return None;
    }
    let (base, days) = if date1904 {
        (
            Date::from_calendar_date(1904, Month::January, 1).ok()?,
            days,
        )
    } else if days >= 61 {
        (
            Date::from_calendar_date(1899, Month::December, 30).ok()?,
            days,
        )
    } else {
        (
            Date::from_calendar_date(1899, Month::December, 31).ok()?,
            days,
        )
    };
    base.checked_add(Duration::days(days))
}

/// A number as Excel shows it at full precision: 15 significant digits, no exponent, trailing zeros dropped.
fn fifteen_digits(n: f64) -> String {
    if n == 0.0 {
        return "0".into();
    }
    let sci = format!("{n:.14e}");
    let (mantissa, exp) = sci.split_once('e').unwrap_or((&sci, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let negative = mantissa.starts_with('-');
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    let point = exp + 1; // digits before the decimal point
    let mut out = String::new();
    if point <= 0 {
        out.push_str("0.");
        out.push_str(&"0".repeat(usize::try_from(-point).unwrap_or(0)));
        out.push_str(&digits);
    } else {
        let point = usize::try_from(point).unwrap_or(0);
        if digits.len() <= point {
            out.push_str(&digits);
            out.push_str(&"0".repeat(point - digits.len()));
        } else {
            out.push_str(&digits[..point]);
            out.push('.');
            out.push_str(&digits[point..]);
        }
    }
    if out.contains('.') {
        out = out.trim_end_matches('0').trim_end_matches('.').to_string();
    }
    if negative { format!("-{out}") } else { out }
}

fn write_csv(rows: &Rows) -> Vec<u8> {
    let width = rows
        .iter()
        .flat_map(|(_, cells)| cells.iter().map(|(c, _)| *c))
        .max()
        .unwrap_or(0);
    let last = rows.iter().map(|(r, _)| *r).max().unwrap_or(0);
    let by_row: HashMap<u32, &Vec<(u32, String)>> = rows.iter().map(|(r, c)| (*r, c)).collect();
    let mut out = String::new();
    for r in 1..=last {
        if let Some(cells) = by_row.get(&r).filter(|c| !c.is_empty()) {
            let mut line = vec![String::new(); width as usize];
            for (c, v) in &**cells {
                line[(*c - 1) as usize] = quote(v);
            }
            out.push_str(&line.join(","));
        }
        out.push('\n');
    }
    out.into_bytes()
}

fn quote(v: &str) -> String {
    if v.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", v.replace('"', "\"\""))
    } else {
        v.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_keep_excels_fifteen_digits() {
        assert_eq!(fifteen_digits(1748.6), "1748.6");
        assert_eq!(fifteen_digits(0.1 + 0.2), "0.3");
        assert_eq!(fifteen_digits(-84.2), "-84.2");
        assert_eq!(fifteen_digits(1_200.0), "1200");
        assert_eq!(fifteen_digits(0.000_25), "0.00025");
        assert_eq!(fifteen_digits(123_456_789_012.34), "123456789012.34");
    }

    #[test]
    fn date_serials_in_both_systems() {
        assert_eq!(
            serial_date(46_328.0, false).map(|d| d.to_string()),
            Some("2026-11-02".into())
        );
        assert_eq!(
            serial_date(46_328.75, false).map(|d| d.to_string()),
            Some("2026-11-02".into())
        );
        assert_eq!(
            serial_date(59.0, false).map(|d| d.to_string()),
            Some("1900-02-28".into())
        );
        assert_eq!(
            serial_date(61.0, false).map(|d| d.to_string()),
            Some("1900-03-01".into())
        );
        assert_eq!(
            serial_date(44_866.0, true).map(|d| d.to_string()),
            Some("2026-11-02".into())
        );
        assert_eq!(serial_date(0.0, false), None);
        // Excel's 1900-02-29 never was: never read as the day before or after it.
        assert_eq!(serial_date(60.0, false), None);
        assert_eq!(serial_date(60.5, false), None);
        assert_eq!(
            serial_date(60.0, true).map(|d| d.to_string()),
            Some("1904-03-01".into())
        );
    }

    #[test]
    fn a_date_cell_on_excels_1900_02_29_is_refused() {
        let sheet = |v: &str| {
            format!(
                "<worksheet xmlns=\"{MAIN}\"><sheetData><row r=\"1\"><c r=\"A1\" s=\"1\"><v>{v}</v></c></row>\
                 </sheetData></worksheet>"
            )
        };
        let e = sheet_rows(&sheet("60"), &[], &[false, true], false).unwrap_err();
        assert!(
            e.contains("date serial 60 is Excel's 1900-02-29, a day that does not exist"),
            "{e}"
        );
        let next = sheet_rows(&sheet("61"), &[], &[false, true], false).unwrap();
        assert_eq!(next, vec![(1, vec![(1, "1900-03-01".to_owned())])]);
    }

    #[test]
    fn date_formats_are_told_from_numbers() {
        assert!(is_date_format("mm/dd/yyyy"));
        assert!(is_date_format("[$-409]d-mmm-yy;@"));
        assert!(!is_date_format("#,##0.00"));
        assert!(!is_date_format("\"day\" 0"));
        assert!(!is_date_format("[Red]0.00"));
    }

    #[test]
    fn cell_references() {
        assert_eq!(a1(1, 1), "A1");
        assert_eq!(a1(28, 12), "AB12");
        assert_eq!(a1(4, 7), "D7");
        assert_eq!(cell_ref("A1"), Some((1, 1)));
        assert_eq!(cell_ref("AB12"), Some((12, 28)));
        assert_eq!(cell_ref("A0"), None);
    }

    #[test]
    fn a_formula_marked_to_calculate_is_its_formula_whatever_it_saved() {
        let sheet = |f: &str| {
            format!(
                "<worksheet xmlns=\"{MAIN}\"><sheetData><row r=\"1\"><c r=\"A1\">{f}<v>9172.63</v></c></row>\
                 </sheetData></worksheet>"
            )
        };
        let read = |f: &str| sheet_rows(&sheet(f), &[], &[], false).unwrap();
        // A nonzero saved value is still not read: the formula is written in its place.
        assert_eq!(
            read("<f ca=\"1\">SUM(B7:B12)</f>"),
            vec![(1, vec![(1, "=SUM(B7:B12)".to_owned())])]
        );
        assert_eq!(
            read("<f ca=\"true\">SUM(B7:B12)</f>"),
            vec![(1, vec![(1, "=SUM(B7:B12)".to_owned())])]
        );
        // A formula not marked to calculate reads as its saved value, as before.
        assert_eq!(
            read("<f>SUM(B7:B12)</f>"),
            vec![(1, vec![(1, "9172.63".to_owned())])]
        );
        // A marked formula with no text, shared from another cell, is refused.
        assert!(
            sheet_rows(
                &sheet("<f ca=\"1\" t=\"shared\" si=\"0\"/>"),
                &[],
                &[],
                false
            )
            .unwrap_err()
            .contains("has not calculated yet")
        );
        // Through the whole CSV a reader sees, the saved number never appears.
        let csv = String::from_utf8(write_csv(&read("<f ca=\"1\">SUM(B7:B12)</f>"))).unwrap();
        assert_eq!(csv, "=SUM(B7:B12)\n");
    }

    #[test]
    fn not_a_workbook_is_left_alone() {
        assert_eq!(to_csv(b"Date,Amount\n"), Ok(None));
        assert_eq!(to_csv(b"PK\x03\x04 not really a zip"), Ok(None));
    }
}
