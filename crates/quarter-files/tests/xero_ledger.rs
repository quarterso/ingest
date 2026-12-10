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

// The head line, the ledger_line records, and the opening_balance_line records (one per account whose Opening Balance
// cell is a typed number). Total, Net movement and Closing Balance rows are never records of either kind.
struct Got {
    head: Value,
    lines: Vec<Value>,
    openings: Vec<Value>,
}

fn read(name: &str) -> Got {
    let r = run(name);
    assert_eq!(r.code, 0, "{name}: {}", r.stderr);
    let mut all = r.stdout.lines();
    let head: Value = serde_json::from_str(all.next().expect("a head line")).unwrap();
    let (mut lines, mut openings) = (Vec::new(), Vec::new());
    for l in all {
        let v: Value = serde_json::from_str(l).unwrap();
        match v["record"]["type"].as_str() {
            Some("ledger_line") => lines.push(v),
            Some("opening_balance_line") => openings.push(v),
            other => panic!("{name}: a record of kind {other:?}: {v}"),
        }
    }
    Got {
        head,
        lines,
        openings,
    }
}

// The rows of each entry, as groups: every ledger line says which entry it belongs to, and a group is sorted by row.
fn entries(g: &Got) -> Vec<Vec<u64>> {
    let mut by = std::collections::BTreeMap::<String, Vec<u64>>::new();
    for v in &g.lines {
        let id = v["record"]["entry"].to_string();
        by.entry(id).or_default().push(v["line"].as_u64().unwrap());
    }
    let mut groups: Vec<Vec<u64>> = by.into_values().collect();
    for r in &mut groups {
        r.sort_unstable();
    }
    groups.sort();
    groups
}

// (row, account, balance_minor) of each opening_balance_line, each standing the day before the period (2026-10-31).
fn expect_openings(g: &Got, want: &[(u64, &str, i64)]) {
    let got: Vec<(u64, String, i64)> = g
        .openings
        .iter()
        .map(|v| {
            assert_eq!(v["record"]["as_of"], "2026-10-31", "{v}");
            assert_eq!(v["record"]["currency"], "USD", "{v}");
            (
                v["line"].as_u64().unwrap(),
                v["record"]["account"].as_str().unwrap().to_owned(),
                v["record"]["balance_minor"].as_i64().unwrap(),
            )
        })
        .collect();
    assert_eq!(got.len(), want.len(), "{got:#?}");
    for (g, w) in got.iter().zip(want) {
        assert!(g.1.contains(w.1), "{g:?} is not {w:?}");
        assert_eq!((g.0, g.2), (w.0, w.2), "{got:#?}");
    }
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

// (a) Every Opening Balance is a typed number: an opening_balance_line each (debits positive), the account's own
// row, and the head never says an opening is not stated. Total, Net movement and Closing Balance give none.
#[test]
fn typed_openings_are_records_and_stated() {
    let g = read("gl-all-row-kinds.xlsx");
    expect_openings(
        &g,
        &[
            (7, "Checking Account", 1_000_000),
            (17, "Accounts Receivable", 200_000),
            (27, "Historical Adjustment", -90_000),
            (34, "Sales Tax", -10_000),
            (41, "Studio Sales", 0),
            (49, "Rent", 0),
        ],
    );
    assert!(
        !g.head.to_string().contains("opening not stated"),
        "{}",
        g.head
    );
}

// (a) Entries: each payment's two sides are one entry citing its own two rows; the two same-day payments of different
// amounts pair by amount; the invoice (receivable, tax and two alike revenue lines) is ONE entry of four rows.
#[test]
fn entries_pair_payments_and_the_invoice_is_one() {
    let g = read("gl-all-row-kinds.xlsx");
    assert_eq!(
        entries(&g),
        [
            vec![8, 18],
            vec![9, 50],
            vec![10, 19],
            vec![11, 20],
            vec![21, 35, 42, 43]
        ]
    );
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
    // The one-sided line is its own entry; the rent payment's two sides are one.
    assert_eq!(entries(&g), [vec![8], vec![9, 16]]);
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
// transaction's lines never merges or drops one. Four records, each citing its own row, in two distinct entries;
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
    // Pairing is one to one, identical candidates in row order: exactly two entries, each one bank row and one receivable
    // row, never one entry of four.
    assert_eq!(entries(&g), [vec![8, 16], vec![9, 17]]);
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
    expect_openings(&g, &[(8, "Checking Account", 500_000)]);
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
        "gl-opening-not-stated.xlsx",
        "gl-split-payment.xlsx",
        "gl-two-split-payments.xlsx",
        "account-transactions.xlsx",
        "account-transactions-sum-contradicts.xlsx",
    ] {
        assert!(Path::new(&fixture(name)).exists(), "{name}");
    }
}

// An Opening Balance whose cells are blank (bank) or formulas (sales) is not stated: no opening_balance_line for it,
// and the head says so. The file still reads (its closing is typed but is not checked against a made-up opening).
#[test]
fn a_blank_or_formula_opening_is_not_stated_and_not_a_record() {
    let g = read("gl-opening-not-stated.xlsx");
    head_says(&g, "opening not stated");
    expect_openings(&g, &[]);
    expect(
        &g,
        &[
            (8, "Checking Account", "2026-11-04", 20_000),
            (15, "Studio Sales", "2026-11-04", -20_000),
        ],
    );
    assert_eq!(entries(&g), [vec![8, 15]]);
}

// A split payment: a bank line of 100.00 against receivable lines of 60.00 and 40.00 (same day, same source, each
// naming the other side). The leftovers net to zero: ONE entry of three lines, three records each citing its row,
// nothing one-sided.
#[test]
fn a_split_payment_is_one_entry_of_three_lines() {
    let g = read("gl-split-payment.xlsx");
    expect(
        &g,
        &[
            (8, "Checking Account", "2026-11-13", 10_000),
            (15, "Accounts Receivable", "2026-11-13", -6_000),
            (16, "Accounts Receivable", "2026-11-13", -4_000),
        ],
    );
    assert_eq!(entries(&g), [vec![8, 15, 16]]);
    assert_eq!(one_sided(&g), Vec::<Value>::new(), "{}", g.head);
    assert!(
        !g.head.to_string().contains("not in the file"),
        "{}",
        g.head
    );
}

// Two split payments the same day between the same accounts (100 against 60 + 40, 50 against 30 + 20): one entry of
// six lines, six records each citing its own row, nothing one-sided, the balance check passes.
#[test]
fn two_split_payments_the_same_day_are_one_entry_of_six_lines() {
    let g = read("gl-two-split-payments.xlsx");
    expect(
        &g,
        &[
            (8, "Checking Account", "2026-11-13", 10_000),
            (9, "Checking Account", "2026-11-13", 5_000),
            (16, "Accounts Receivable", "2026-11-13", -6_000),
            (17, "Accounts Receivable", "2026-11-13", -4_000),
            (18, "Accounts Receivable", "2026-11-13", -3_000),
            (19, "Accounts Receivable", "2026-11-13", -2_000),
        ],
    );
    assert_eq!(entries(&g), [vec![8, 9, 16, 17, 18, 19]]);
    assert_eq!(one_sided(&g), Vec::<Value>::new(), "{}", g.head);
}

// The head's object for the one account whose name contains `name`.
fn account_head(g: &Got, name: &str) -> Value {
    g.head["accounts"]
        .as_array()
        .expect("the head lists its accounts")
        .iter()
        .find(|a| a["account"].as_str().is_some_and(|n| n.contains(name)))
        .unwrap_or_else(|| panic!("no account {name} in the head: {}", g.head))
        .clone()
}

fn says(a: &Value) -> Vec<String> {
    a["says"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_owned())
        .collect()
}

// A Total that is a formula (a SUM, or the final Total pointing back at it with =E12) is not stated: the head says
// "totals not stated" and labels the totals computed, and nothing in the head says they were checked or tied.
#[test]
fn account_transactions_formula_totals_are_not_stated_and_never_checked() {
    let g = read("account-transactions.xlsx");
    let a = account_head(&g, "Checking Account");
    assert_eq!(a["totals"], "computed", "the account head for this check");
    assert!(
        says(&a).contains(&"totals not stated".to_owned()),
        "the account head for this check"
    );
    // The closing check is about the Closing Balance, not the totals: leave it out, and nothing else may say tied or checked.
    let mut totals_only = a.clone();
    totals_only.as_object_mut().unwrap().remove("closing_check");
    let text = totals_only.to_string();
    assert!(
        !text.contains("\"totals\":\"stated\""),
        "the account head for this check"
    );
    assert!(
        !text.contains("checked") && !text.contains("tie"),
        "totals must not read as checked or tied"
    );
    assert!(
        a.get("totals_check").is_none(),
        "the account head for this check"
    );
}

// The same words for General Ledger Detail's formula Total with no cached value.
#[test]
fn gl_formula_total_with_no_cache_says_totals_not_stated() {
    let g = read("gl-formula-total-no-cache.xlsx");
    head_says(&g, "totals not stated");
    head_says(&g, "computed");
    let a = account_head(&g, "Checking Account");
    assert_eq!(a["totals"], "computed", "the account head for this check");
    assert!(
        says(&a).contains(&"totals not stated".to_owned()),
        "the account head for this check"
    );
}

// A SUM Total whose range contradicts the lines is still refused, naming the row, the account, the formula and the
// rows the Total should cover (the lines are rows 9 to 11; the debit Total stops at row 10).
#[test]
fn a_sum_total_that_contradicts_the_lines_is_refused_with_the_rows_it_should_cover() {
    let why = refused("account-transactions-sum-contradicts.xlsx");
    assert!(names_row(&why, 12), "{why}");
    assert!(
        why.contains(
            "Total for 090 - Checking Account is =SUM(F9:F10) but the account's lines are rows 9 to 11"
        ),
        "{why}"
    );
}

// ---- Round 2. Assert messages here never print a refusal, a head or an account name.

// A refusal of an .xlsx says "file", never "CSV file".
fn says_file_not_csv(why: &str) {
    assert!(
        why.contains("refusing this file") && !why.contains("CSV file"),
        "the refusal's noun for a workbook"
    );
}

// (2) A transaction whose every side is in the file but whose lines do not balance is refused, naming the rows.
#[test]
fn a_transaction_with_every_side_in_the_file_that_does_not_balance_is_refused() {
    let why = refused("gl-invoice-unbalanced.xlsx");
    assert!(why.contains("rows 8, 15, 22"), "the rows of the invoice");
    assert!(why.contains("every side in the file"), "the reason");
    says_file_not_csv(&why);
    let why = refused("gl-pair-unbalanced.xlsx");
    assert!(why.contains("rows 8, 15"), "the rows of the payment");
}

// (4) An account with no Opening Balance row: opening not stated, no opening_balance_line, the closing check not run
// (the typed closing of 1250.00 would not equal any opening plus the lines, and the file still reads).
#[test]
fn an_account_with_no_opening_row_is_not_stated_and_its_closing_is_not_checked() {
    let g = read("gl-no-opening-row.xlsx");
    let a = account_head(&g, "Checking Account");
    assert_eq!(a["opening"], "not stated");
    assert_eq!(a["closing"], "stated");
    assert_eq!(a["closing_check"], "not run");
    assert!(
        says(&a).contains(&"opening not stated".to_owned()),
        "the account says its opening is not stated"
    );
    // Only the sales account has an Opening Balance row.
    expect_openings(&g, &[(14, "Studio Sales", 0)]);
    assert_eq!(
        g.lines.len(),
        4,
        "the four lines still read as records of their rows"
    );
}

// (5) A Related account the file writes in lower case is named in the head as the matching heading writes it.
#[test]
fn a_related_account_is_named_as_its_heading_writes_it() {
    let g = read("gl-related-lower-case.xlsx");
    let one = one_sided(&g);
    assert_eq!(one.len(), 1, "one one-sided line");
    assert_eq!(one[0]["rows"], serde_json::json!([9]));
    assert_eq!(one[0]["related"], "400 - Studio Sales");
}

// (6a) A formula in a line's Debit or Credit is never read as an amount.
#[test]
fn a_formula_in_a_lines_debit_or_credit_is_refused_as_a_formula() {
    for name in ["gl-line-debit-formula.xlsx", "gl-line-credit-formula.xlsx"] {
        let why = refused(name);
        assert!(names_row(&why, 8), "the row of the line");
        assert!(
            why.contains("is a formula; a formula is never read as an amount"),
            "the refusal says it is a formula"
        );
    }
}

// (6b) A date that is a formula is refused as a formula.
#[test]
fn a_date_that_is_a_formula_is_refused_as_a_formula() {
    let why = refused("gl-date-formula.xlsx");
    assert!(names_row(&why, 8), "the row of the line");
    assert!(
        why.contains("is a formula; a formula is never read as a date"),
        "the refusal says the date is a formula"
    );
}

// (6c) An opening that is a formula is "not stated" only, never "computed" as well.
#[test]
fn an_opening_that_is_a_formula_is_never_computed() {
    let g = read("gl-opening-not-stated.xlsx");
    for name in ["Checking Account", "Studio Sales"] {
        assert_eq!(account_head(&g, name)["opening"], "not stated");
    }
}

// (6d) Every account saying "No transactions": no record and no refusal; the head still lists the accounts.
#[test]
fn a_report_where_every_account_has_no_transactions_reads_with_no_record() {
    let g = read("gl-only-no-transactions.xlsx");
    assert_eq!(g.lines.len(), 0);
    assert_eq!(g.openings.len(), 0);
    assert_eq!(g.head["accounts"].as_array().map(Vec::len), Some(2));
}

// (6e) An account heading with no code is refused, naming its row.
#[test]
fn an_account_heading_without_its_code_is_refused_naming_the_row() {
    let why = refused("gl-uncoded-heading.xlsx");
    assert!(names_row(&why, 13), "the row of the heading");
    assert!(why.contains("lacks its code"), "the refusal says why");
}

fn merged(g: &Got) -> Vec<Value> {
    g.head["merged"].as_array().cloned().unwrap_or_default()
}

// Entry merging: two different invoices the same day are two entries; two identical invoices are two entries, in
// row order; two invoices that no Reference can split are one entry, listed as merged.
#[test]
fn two_invoices_the_same_day_are_two_entries_unless_no_reference_splits_them() {
    for name in [
        "gl-two-different-invoices.xlsx",
        "gl-two-identical-invoices.xlsx",
    ] {
        let g = read(name);
        assert_eq!(g.lines.len(), 6);
        assert_eq!(entries(&g), [vec![8, 16, 24], vec![9, 17, 25]]);
        assert_eq!(merged(&g).len(), 0, "nothing merged");
    }
    let g = read("gl-two-invoices-merged.xlsx");
    assert_eq!(g.lines.len(), 6);
    assert_eq!(entries(&g), [vec![8, 9, 16, 17, 24, 25]]);
    let m = merged(&g);
    assert_eq!(m.len(), 1, "one merged entry");
    assert_eq!(m[0]["rows"], serde_json::json!([8, 9, 16, 17, 24, 25]));
    assert_eq!(
        m[0]["note"],
        "the file does not show which lines belong together"
    );
}

// (z) Two invoices whose lines carry References, but not ones that split them into balancing parts (the two tax lines
// share one reference): nothing is guessed. The six lines are one entry, listed in `merged` with exactly their rows,
// the day, the source and the note, and every line is still its own record citing its own row.
#[test]
fn two_invoices_that_references_cannot_split_into_balancing_parts_stay_merged() {
    let g = read("gl-two-invoices-shared-tax-reference.xlsx");
    head_says(&g, GL);
    let want = [
        (8, "Accounts Receivable", 33000),
        (9, "Accounts Receivable", 44000),
        (16, "Sales Tax", -3000),
        (17, "Sales Tax", -4000),
        (24, "Studio Sales", -30000),
        (25, "Studio Sales", -40000),
    ];
    let got = seen(&g);
    assert_eq!(got.len(), want.len(), "six records, one per line");
    for (s, w) in got.iter().zip(want) {
        assert_eq!((s.0, s.2.as_str(), s.3), (w.0, "2026-11-18", w.2));
        assert!(s.1.contains(w.1), "row {}: the account", s.0);
    }
    assert_eq!(entries(&g), [vec![8, 9, 16, 17, 24, 25]], "one entry");
    let m = merged(&g);
    assert_eq!(m.len(), 1, "one merged entry");
    assert_eq!(m[0]["rows"], serde_json::json!([8, 9, 16, 17, 24, 25]));
    assert_eq!(m[0]["date"], "2026-11-18");
    assert_eq!(m[0]["source"], "Receivable Invoice");
    assert_eq!(
        m[0]["note"],
        "the file does not show which lines belong together"
    );
    assert_eq!(one_sided(&g).len(), 0, "nothing one-sided");
}

// Split plus stray: exactly one set of lines nets to zero, so it is one entry and the stray is one-sided.
#[test]
fn a_split_payment_with_a_stray_line_is_one_entry_and_the_stray_is_one_sided() {
    let g = read("gl-split-plus-stray.xlsx");
    assert_eq!(entries(&g), [vec![8, 16, 17], vec![9]]);
    let one = one_sided(&g);
    assert_eq!(one.len(), 1, "the stray alone");
    assert_eq!(one[0]["rows"], serde_json::json!([9]));
}

// Two sets net to zero: no guess, every line one-sided, no refusal.
#[test]
fn two_ways_to_net_to_zero_leave_every_line_one_sided() {
    let g = read("gl-split-plus-stray-ambiguous.xlsx");
    assert_eq!(g.lines.len(), 7);
    assert_eq!(entries(&g).len(), 7, "each line its own entry");
    let rows: Vec<Value> = one_sided(&g).iter().map(|o| o["rows"].clone()).collect();
    assert_eq!(
        rows,
        [
            serde_json::json!([8, 9, 10]),
            serde_json::json!([17, 18, 19, 20])
        ]
    );
}

// The search stops at 12 lines: 12 lines with no zero set and every side in the file are refused; 13 are not searched
// and not guessed at, so they read as one-sided.
#[test]
fn the_zero_set_search_stops_at_twelve_lines() {
    let why = refused("gl-twelve-lines-unbalanced.xlsx");
    assert!(
        why.contains("every side in the file"),
        "twelve lines are refused"
    );
    let g = read("gl-thirteen-lines-unbalanced.xlsx");
    assert_eq!(g.lines.len(), 13);
    assert_eq!(one_sided(&g).len(), 2, "thirteen lines are one-sided");
}

// (g) A SUM Total in General Ledger Detail whose range contradicts the lines is refused like Account Transactions'.
#[test]
fn a_gl_sum_total_that_contradicts_the_lines_is_refused_with_the_rows_it_should_cover() {
    let why = refused("gl-sum-contradicts.xlsx");
    assert!(names_row(&why, 10), "the Total row");
    assert!(
        why.contains(
            "Total for 090 - Checking Account is =SUM(E8:E8) but the account's lines are rows 8 to 9"
        ),
        "the account, the formula and the rows it should cover"
    );
}

// (h) A line dated outside the title's period is refused, naming the row and the period.
#[test]
fn a_line_dated_outside_the_titles_period_is_refused() {
    let why = refused("gl-outside-period.xlsx");
    assert!(names_row(&why, 8), "the row of the line");
    assert!(
        why.contains("2026-12-02") && why.contains("2026-11-01") && why.contains("2026-11-30"),
        "the date and the period"
    );
}

// Every round 2 fixture exists next to its generator.
#[test]
fn every_round_two_fixture_exists() {
    for name in [
        "gl-invoice-unbalanced.xlsx",
        "gl-pair-unbalanced.xlsx",
        "gl-no-opening-row.xlsx",
        "gl-related-lower-case.xlsx",
        "gl-line-debit-formula.xlsx",
        "gl-line-credit-formula.xlsx",
        "gl-date-formula.xlsx",
        "gl-only-no-transactions.xlsx",
        "gl-uncoded-heading.xlsx",
        "gl-two-different-invoices.xlsx",
        "gl-two-identical-invoices.xlsx",
        "gl-two-invoices-merged.xlsx",
        "gl-split-plus-stray.xlsx",
        "gl-split-plus-stray-ambiguous.xlsx",
        "gl-twelve-lines-unbalanced.xlsx",
        "gl-thirteen-lines-unbalanced.xlsx",
        "gl-sum-contradicts.xlsx",
        "gl-outside-period.xlsx",
        "gl-two-invoices-shared-tax-reference.xlsx",
    ] {
        assert!(Path::new(&fixture(name)).exists(), "a round 2 fixture");
    }
}
