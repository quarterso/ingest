// SPDX-License-Identifier: Apache-2.0
// Lane I2: three named refusals when ingest cannot read a bank file, each with its own crafted
// fixture. A refusal must name its own distinct reason, never a generic "cannot read" error:
//   (1) the bytes are not valid UTF-8,
//   (2) a date cell is ambiguous (fits more than one candidate format as different days),
//   (3) a camt.052 ISO 20022 report, which ingest does not read (it reads camt.053).

use readers::csv::{CURRENCY, Columns, DATE_FORMAT, DECIMAL, THOUSANDS, read as read_csv};
use readers::files::read as read_file;
use readers::{Error, Fingerprints};

fn fixture(name: &str) -> Vec<u8> {
    let path = format!("{}/tests/refusals/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(&path).unwrap_or_else(|e| panic!("reading fixture {path}: {e}"))
}

// Bank CSV columns with NO date format pinned, so the date column decides its own format and an
// ambiguous cell is refused rather than guessed.
fn columns_deducing_dates() -> Columns<'static> {
    Columns {
        date: None,
        description: None,
        amount: None,
        credit: None,
        debit: None,
        id: None,
        balance: None,
        currency_column: None,
        date_format: DATE_FORMAT,
        date_format_given: false,
        thousands: Some(THOUSANDS),
        decimal: DECIMAL,
        currency: CURRENCY,
        source: "checking",
        positive_is_money_in: false,
        charges: None,
        identity: None,
        headerless: false,
        held: None,
    }
}

fn csv_refusal(name: &str, c: &Columns) -> String {
    match read_csv(&fixture(name), c) {
        Err(Error::Csv(why)) => why,
        Err(e) => panic!("{name}: expected a CSV refusal, got {e}"),
        Ok(s) => panic!("{name}: expected a refusal, read {} lines", s.lines.len()),
    }
}

// (1) Not valid UTF-8: the refusal names the encoding problem, nothing about the body.
#[test]
fn not_utf8_is_refused_naming_the_encoding() {
    let why = csv_refusal("not_utf8.csv", &columns_deducing_dates());
    assert!(
        why.to_lowercase().contains("utf-8"),
        "refusal must name the UTF-8 encoding problem: {why}"
    );
}

// (2) Ambiguous date: 01/02/2026 reads as both month-first and day-first as different days. The
// refusal names the ambiguity AND lists the candidate formats it could not decide between.
#[test]
fn ambiguous_date_is_refused_naming_both_candidate_formats() {
    let why = csv_refusal("ambiguous_date.csv", &columns_deducing_dates());
    let low = why.to_lowercase();
    assert!(
        low.contains("month") && low.contains("day"),
        "refusal must name the month-first / day-first ambiguity: {why}"
    );
    // Both candidate formats the cell could be read as must be named.
    assert!(
        why.contains("%m/%d/%Y") && why.contains("%d/%m/%Y"),
        "refusal must list both candidate date formats: {why}"
    );
}

// (3) camt.052 is an ISO 20022 report ingest does not read (it reads camt.053). The refusal names
// camt.052 as the unsupported format, not a generic "not a bank file" message.
#[test]
fn camt_052_is_refused_naming_it_as_unsupported() {
    let keys = Fingerprints::new(&[7; 32]);
    let why = match read_file(&fixture("report.camt052.xml"), &keys) {
        Err(e) => e.to_string(),
        Ok(_) => panic!("camt.052 must be refused, not read"),
    };
    let low = why.to_lowercase();
    assert!(
        low.contains("camt.052"),
        "refusal must name camt.052 as the unsupported format: {why}"
    );
    // And it must not be mistaken for the supported camt.053.
    assert!(
        low.contains("camt.053") || low.contains("csv"),
        "refusal should point at the supported path (camt.053 / CSV): {why}"
    );
}
