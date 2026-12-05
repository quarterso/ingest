// SPDX-License-Identifier: Apache-2.0
// Acceptance tests for direction (money in positive, money out negative) on the simulated personal statements in
// `fixtures/personal/avery`, made up by `tools/simulate_personal.py`. One test per CSV layout plus the OFX, each
// reading the committed file and checking every line's sign against the convention the layout documents. These
// guard the card-positive silent-direction bug: a charge written positive with a Type of Sale must read money out.
use readers::csv::{self, Columns};
use readers::{Fingerprints, files};

fn cols(date_format: &'static str) -> Columns<'static> {
    Columns {
        date: None,
        description: None,
        amount: None,
        credit: None,
        debit: None,
        id: None,
        balance: None,
        currency_column: None,
        date_format,
        date_format_given: true,
        thousands: Some(csv::THOUSANDS),
        decimal: csv::DECIMAL,
        currency: csv::CURRENCY,
        source: "avery",
        positive_is_money_in: false,
        charges: None,
        identity: None,
        held: None,
        headerless: false,
    }
}

fn fixture(name: &str) -> String {
    let path = format!(
        "{}/../../fixtures/personal/avery/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read_to_string(path).unwrap()
}

// Each data row's cells, in file order, skipping the header and blank lines.
fn data_rows(text: &str) -> Vec<Vec<String>> {
    text.lines()
        .skip(1)
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.split(',').map(|c| c.trim().to_owned()).collect())
        .collect()
}

// Minor units from a plain decimal cell, without floating point: sign, whole dollars, and up to two cents.
fn minor(cell: &str) -> i64 {
    let c = cell.trim().replace(',', "");
    let neg = c.starts_with('-');
    let c = c.trim_start_matches(['-', '+']);
    let (whole, frac) = c.split_once('.').unwrap_or((c, ""));
    let frac = format!("{frac:0<2}");
    let v = whole.parse::<i64>().unwrap() * 100 + frac[..2].parse::<i64>().unwrap();
    if neg { -v } else { v }
}

// The signed amounts a reader gives, in file order.
fn amounts(text: &str, c: &Columns) -> Vec<i64> {
    csv::read(text.as_bytes(), c)
        .unwrap_or_else(|e| panic!("{e}"))
        .lines
        .iter()
        .map(|l| l.record["amount_minor"].as_i64().unwrap())
        .collect()
}

#[test]
fn checking_signed_reads_each_amount_as_written() {
    let text = fixture("checking-signed.csv");
    let want: Vec<i64> = data_rows(&text).iter().map(|r| minor(&r[2])).collect();
    assert_eq!(amounts(&text, &cols("%m/%d/%Y")), want);
    assert!(want.iter().any(|&a| a > 0) && want.iter().any(|&a| a < 0));
}

#[test]
fn checking_debit_credit_reads_a_credit_in_and_a_debit_out() {
    let text = fixture("checking-debit-credit.csv");
    // Columns: Date, Description, Debit, Credit. A credit is money in (+), a debit money out (-).
    let want: Vec<i64> = data_rows(&text)
        .iter()
        .map(|r| {
            if r[3].is_empty() {
                -minor(&r[2])
            } else {
                minor(&r[3])
            }
        })
        .collect();
    assert_eq!(amounts(&text, &cols("%Y-%m-%d")), want);
}

#[test]
fn card_positive_reads_a_sale_as_money_out_and_a_return_as_money_in() {
    let text = fixture("card-positive.csv");
    // Columns: Transaction Date, Post Date, Description, Category, Type, Amount. Charges are written positive; the
    // Type column names the direction, so a Sale is money out and a Return money in, whatever the amount's sign.
    let rows = data_rows(&text);
    let want: Vec<i64> = rows
        .iter()
        .map(|r| {
            let sign = if r[4].eq_ignore_ascii_case("return") {
                1
            } else {
                -1
            };
            sign * minor(&r[5]).abs()
        })
        .collect();
    let got = amounts(&text, &cols("%m/%d/%Y"));
    assert_eq!(got, want);
    // The bug was that a charge read money in: assert every Sale is strictly negative.
    for (r, a) in rows.iter().zip(&got) {
        if r[4].eq_ignore_ascii_case("sale") {
            assert!(*a < 0, "Sale {} read as {a}", r[2]);
        }
    }
}

#[test]
fn card_signed_matches_card_positive_line_for_line() {
    // The two card layouts hold the same transactions; read correctly they give the same signed amounts.
    let positive = amounts(&fixture("card-positive.csv"), &cols("%m/%d/%Y"));
    let signed = amounts(&fixture("card-signed.csv"), &cols("%Y-%m-%d"));
    assert_eq!(positive, signed);
}

#[test]
fn checking_ofx_matches_the_signed_checking_csv() {
    let ofx = files::read(
        fixture("checking.ofx").as_bytes(),
        &Fingerprints::new(&[0; 32]),
    )
    .unwrap();
    let mut ofx_amounts: Vec<i64> = ofx
        .lines
        .iter()
        .map(|l| l.record["amount_minor"].as_i64().unwrap())
        .collect();
    let csv_text = fixture("checking-signed.csv");
    let mut csv_amounts = amounts(&csv_text, &cols("%m/%d/%Y"));
    ofx_amounts.sort_unstable();
    csv_amounts.sort_unstable();
    assert_eq!(ofx_amounts, csv_amounts);
}
