// SPDX-License-Identifier: Apache-2.0
// Xero's two ledger exports, General Ledger Detail and Account Transactions, read through the binary: each fixture in
// fixtures/xero (written by make-xero-ledger-fixtures.py, every name and number invented) reads to the records and
// header notes pinned here, and every record cites the sheet row it came from. Amounts are minor units, debits
// positive and credits negative, as every ledger_line is.
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/xero")
        .join(name)
}

fn config() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarter-ingest-xero-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

struct Read {
    code: i32,
    stdout: String,
    stderr: String,
}

fn run(name: &str) -> Read {
    let out = Command::new(env!("CARGO_BIN_EXE_quarter-ingest"))
        .args(["read", "--format", "jsonl", "--schema-version"])
        .arg(fixture(name))
        .env("XDG_CONFIG_HOME", config())
        .output()
        .unwrap();
    Read {
        code: out.status.code().unwrap_or(-1),
        stdout: String::from_utf8(out.stdout).unwrap(),
        stderr: String::from_utf8(out.stderr).unwrap(),
    }
}

// The head line, and the ledger_line records (the only record kind a summary row may never become). Anything else on
// the file may only be an opening_balance_line.
struct Got {
    head: Value,
    lines: Vec<Value>,
}

fn read(name: &str) -> Got {
    let r = run(name);
    assert_eq!(r.code, 0, "{name}: {}", r.stderr);
    let mut all = r.stdout.lines();
    let head: Value = serde_json::from_str(all.next().expect("a head line")).unwrap();
    let mut lines = Vec::new();
    for l in all {
        let v: Value = serde_json::from_str(l).unwrap();
        match v["record"]["type"].as_str() {
            Some("ledger_line") => lines.push(v),
            Some("opening_balance_line") => {}
            other => panic!("{name}: a record of kind {other:?}: {v}"),
        }
    }
    Got { head, lines }
}

// (row, account, day, amount_minor) of each ledger line, in row order.
fn seen(g: &Got) -> Vec<(u64, String, String, i64)> {
    g.lines
        .iter()
        .map(|v| {
            let r = &v["record"];
            (
                v["line"].as_u64().expect("every record cites its row"),
                r["account"].as_str().unwrap().to_owned(),
                r["day"].as_str().unwrap().to_owned(),
                r["amount_minor"].as_i64().unwrap(),
            )
        })
        .collect()
}

// The same, with an account written as its name alone ("Checking Account" for "090 - Checking Account"), so a reader
// may keep the code or drop it.
fn expect(g: &Got, want: &[(u64, &str, &str, i64)]) {
    let got = seen(g);
    assert_eq!(got.len(), want.len(), "{got:#?}");
    for (g, w) in got.iter().zip(want) {
        assert_eq!(g.0, w.0, "row: {got:#?}");
        assert!(
            g.1.contains(w.1),
            "row {}: account {:?} is not {:?}",
            g.0,
            g.1,
            w.1
        );
        assert_eq!((g.2.as_str(), g.3), (w.2, w.3), "row {}", g.0);
    }
}

fn head_says(g: &Got, text: &str) {
    assert!(
        g.head.to_string().contains(text),
        "the head line lacks {text:?}: {}",
        g.head
    );
}

fn one_sided(g: &Got) -> Vec<Value> {
    g.head["one_sided"].as_array().cloned().unwrap_or_default()
}

fn refused(name: &str) -> String {
    let r = run(name);
    assert_eq!(r.code, 1, "{name} must be refused: {}", r.stdout);
    assert_eq!(
        r.stdout, "",
        "{name}: a refused file prints nothing on stdout"
    );
    r.stderr
}

fn names_row(why: &str, row: u32) -> bool {
    why.contains(&format!("row {row}")) || why.contains(&format!("line {row}"))
}

const GL: &str = "xero-general-ledger-detail";

// (a) Every row kind. Opening, Total, Net movement, Closing Balance, the final Total and "No transactions" are
// structure: none is a record. Fifteen lines, each its own record citing its own row.
#[test]
fn every_row_kind_reads_and_only_the_lines_are_records() {
    let g = read("gl-all-row-kinds.xlsx");
    head_says(&g, GL);
    expect(
        &g,
        &[
            (8, "Checking Account", "2026-11-03", 57_500),
            (9, "Checking Account", "2026-11-05", -120_000),
            (10, "Checking Account", "2026-11-10", 20_000),
            (11, "Checking Account", "2026-11-10", 34_000),
            (18, "Accounts Receivable", "2026-11-03", -57_500),
            (19, "Accounts Receivable", "2026-11-10", -20_000),
            (20, "Accounts Receivable", "2026-11-10", -34_000),
            (21, "Accounts Receivable", "2026-11-12", 108_000),
            (35, "Sales Tax", "2026-11-12", -8_000),
            (42, "Studio Sales", "2026-11-12", -50_000),
            (43, "Studio Sales", "2026-11-12", -50_000),
            (50, "Rent", "2026-11-05", 120_000),
        ],
    );
    // Every closing and opening is a typed number: stated, so nothing says it is not.
    assert!(
        !g.head.to_string().contains("closing not stated"),
        "{}",
        g.head
    );
}

// (a) The payment's two sides carry different References, and the file shows both sides: nothing is one-sided.
// The two Wren payments (same day, same accounts, different amounts) and the invoice (a receivable debit against a tax
// credit and two alike revenue credits) all balance in the file.
#[test]
fn a_payment_with_two_references_and_an_invoice_with_alike_lines_are_whole() {
    let g = read("gl-all-row-kinds.xlsx");
    assert_eq!(one_sided(&g), Vec::<Value>::new(), "{}", g.head);
    assert!(
        !g.head.to_string().contains("not in the file"),
        "{}",
        g.head
    );
    // The two alike revenue lines are two records, rows 42 and 43, never merged into one of 1000.
    let alike: Vec<_> = seen(&g)
        .into_iter()
        .filter(|l| l.0 == 42 || l.0 == 43)
        .collect();
    assert_eq!(alike.len(), 2);
    assert_eq!(alike[0].3, alike[1].3);
}

// (a) Two same-day payments between the same accounts with different amounts: four records, each its own row.
#[test]
fn two_same_day_payments_of_different_amounts_stay_four_records() {
    let g = read("gl-all-row-kinds.xlsx");
    let rows: Vec<u64> = seen(&g)
        .into_iter()
        .filter(|l| [10, 11, 19, 20].contains(&l.0))
        .map(|l| l.0)
        .collect();
    assert_eq!(rows, [10, 11, 19, 20]);
    assert_eq!(one_sided(&g).len(), 0, "{}", g.head);
}

// (a) The opening is stated (a typed number) for each account and so is its closing.
#[test]
fn typed_openings_and_closings_are_stated() {
    let g = read("gl-all-row-kinds.xlsx");
    let text = g.head.to_string();
    assert!(text.contains("stated"), "{text}");
    assert!(!text.contains("not stated"), "{text}");
}

// (b) A formula Total with no cached value is not evidence: the totals are Ingest's own, labelled computed.
#[test]
fn a_formula_total_with_no_cache_reads_and_its_total_is_computed() {
    let g = read("gl-formula-total-no-cache.xlsx");
    head_says(&g, GL);
    head_says(&g, "computed");
    expect(
        &g,
        &[
            (8, "Checking Account", "2026-11-04", 30_000),
            (15, "Studio Sales", "2026-11-04", -30_000),
        ],
    );
}

// (c) A payment whose other side is truly not in the file: a record of the bank account, named one-sided with its row,
// never balanced by guessing. The rent payment pairs with its own other side and is not listed.
#[test]
fn a_one_sided_payment_is_a_record_and_listed_in_the_head() {
    let g = read("gl-one-sided-payment.xlsx");
    expect(
        &g,
        &[
            (8, "Checking Account", "2026-11-06", 25_000),
            (9, "Checking Account", "2026-11-08", -120_000),
            (16, "Rent", "2026-11-08", 120_000),
        ],
    );
    let one = one_sided(&g);
    assert_eq!(one.len(), 1, "{}", g.head);
    assert_eq!(one[0]["rows"], serde_json::json!([8]));
    assert!(
        one[0]["account"]
            .as_str()
            .unwrap()
            .contains("Checking Account")
    );
    assert_eq!(one[0]["source"], "Receivable Payment");
    assert_eq!(one[0]["date"], "2026-11-06");
    head_says(&g, "the other side of this transaction is not in the file");
}

// (d) A literal Closing Balance that is not opening + debits - credits: the file is refused, naming its row.
#[test]
fn a_literal_closing_that_disagrees_with_the_lines_is_refused_naming_the_row() {
    let why = refused("gl-closing-disagrees.xlsx");
    assert!(names_row(&why, 11), "{why}");
    assert!(why.contains("Closing Balance"), "{why}");
}

// (e) A formula Closing Balance is not stated: the check is not run for that account and the file reads, saying so.
#[test]
fn a_formula_closing_balance_is_not_stated_and_not_checked() {
    let g = read("gl-closing-formula.xlsx");
    head_says(&g, GL);
    head_says(&g, "closing not stated");
    expect(
        &g,
        &[
            (8, "Checking Account", "2026-11-04", 20_000),
            (15, "Studio Sales", "2026-11-04", -20_000),
        ],
    );
}

// (f) A Running Balance column with stale saved values changes no answer: the same records as the file with correct
// saved values.
#[test]
fn a_stale_running_balance_changes_no_answer() {
    let stale = read("gl-running-balance-stale.xlsx");
    let right = read("gl-running-balance-correct.xlsx");
    expect(
        &stale,
        &[
            (8, "Checking Account", "2026-11-04", 20_000),
            (9, "Checking Account", "2026-11-09", -7_500),
            (16, "Studio Sales", "2026-11-04", -20_000),
            (23, "Supplies", "2026-11-09", 7_500),
        ],
    );
    let records = |g: &Got| -> Vec<Value> { g.lines.iter().map(|v| v["record"].clone()).collect() };
    assert_eq!(records(&stale), records(&right));
    assert_eq!(one_sided(&stale), one_sided(&right));
    assert_eq!(stale.head.to_string(), right.head.to_string());
}

// (g) Two identical same-day payments (same date, source, accounts and amount, different References): grouping a
// transaction's lines never merges or drops one. Four records, each citing its own row, each its own (entry, row);
// the whole balances, so no refusal and nothing is one-sided.
#[test]
fn two_identical_same_day_payments_stay_four_records() {
    let g = read("gl-identical-payments.xlsx");
    expect(
        &g,
        &[
            (8, "Checking Account", "2026-11-11", 12_500),
            (9, "Checking Account", "2026-11-11", 12_500),
            (16, "Accounts Receivable", "2026-11-11", -12_500),
            (17, "Accounts Receivable", "2026-11-11", -12_500),
        ],
    );
    let mut keys: Vec<(String, u64)> = g
        .lines
        .iter()
        .map(|v| {
            (
                v["record"]["entry"].to_string(),
                v["line"].as_u64().unwrap(),
            )
        })
        .collect();
    keys.sort();
    keys.dedup();
    assert_eq!(keys.len(), 4, "{keys:?}");
    assert_eq!(one_sided(&g), Vec::<Value>::new(), "{}", g.head);
    assert!(
        !g.head.to_string().contains("not in the file"),
        "{}",
        g.head
    );
}

// A text date in a transaction row is refused, naming the row; only a date cell (a day number) reads.
#[test]
fn a_text_date_in_a_transaction_row_is_refused() {
    let why = refused("gl-text-date.xlsx");
    assert!(why.to_lowercase().contains("date"), "{why}");
    assert!(names_row(&why, 8), "{why}");
}

// Account Transactions: the same shape for one account (a Gross column too); its Total row, a formula with the final
// Total pointing back at it (=E12), is structure and ends the report.
#[test]
fn an_account_transactions_report_reads_its_lines_and_names_its_format() {
    let g = read("account-transactions.xlsx");
    head_says(&g, "xero-account-transactions");
    expect(
        &g,
        &[
            (9, "Checking Account", "2026-11-03", 57_500),
            (10, "Checking Account", "2026-11-05", -120_000),
            (11, "Checking Account", "2026-11-18", 15_000),
        ],
    );
}

// Every fixture the tests above read is committed next to its generator.
#[test]
fn every_fixture_exists() {
    for name in [
        "gl-all-row-kinds.xlsx",
        "gl-formula-total-no-cache.xlsx",
        "gl-one-sided-payment.xlsx",
        "gl-closing-disagrees.xlsx",
        "gl-closing-formula.xlsx",
        "gl-running-balance-stale.xlsx",
        "gl-running-balance-correct.xlsx",
        "gl-identical-payments.xlsx",
        "gl-text-date.xlsx",
        "account-transactions.xlsx",
    ] {
        assert!(Path::new(&fixture(name)).exists(), "{name}");
    }
}
