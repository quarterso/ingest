// SPDX-License-Identifier: Apache-2.0
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use serde_json::{Value, json};
use time::macros::date;

use super::{Book, Given, Report, System, read, read_given};
use crate::Error;

const FILES: [(&str, System, Report); 8] = [
    (
        "quickbooks-general-ledger.csv",
        System::QuickBooks,
        Report::GeneralLedger,
    ),
    (
        "quickbooks-journal.csv",
        System::QuickBooks,
        Report::Journal,
    ),
    (
        "quickbooks-trial-balance.csv",
        System::QuickBooks,
        Report::TrialBalance,
    ),
    (
        "quickbooks-account-list.csv",
        System::QuickBooks,
        Report::AccountList,
    ),
    (
        "xero-general-ledger.csv",
        System::Xero,
        Report::GeneralLedger,
    ),
    ("xero-journal.csv", System::Xero, Report::Journal),
    ("xero-trial-balance.csv", System::Xero, Report::TrialBalance),
    (
        "xero-chart-of-accounts.csv",
        System::Xero,
        Report::AccountList,
    ),
];

fn sample(name: &str) -> Vec<u8> {
    std::fs::read(format!(
        "{}/../../fixtures/books/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

fn book(name: &str) -> Book {
    read(&sample(name), "USD").unwrap()
}

fn cash(account: &str) -> bool {
    [
        "Mercury Checking",
        "Mercury Savings",
        "Business Bank Account",
        "Savings Account",
    ]
    .contains(&account)
}

fn by_id(b: &Book) -> BTreeMap<String, Value> {
    b.records(cash)
        .into_iter()
        .map(|r| (r["external_id"].as_str().unwrap().to_owned(), r))
        .collect()
}

fn refused(text: &str, why: &str) {
    match read(text.as_bytes(), "USD") {
        Err(e @ Error::Csv(_)) => assert!(e.to_string().contains(why), "{e}"),
        Err(e) => panic!("{e}"),
        Ok(b) => panic!("read {:?} {:?}", b.system, b.report),
    }
}

#[test]
fn each_export_is_known_by_its_system_and_report() {
    for (name, system, report) in FILES {
        let b = book(name);
        assert_eq!((b.system, b.report), (system, report), "{name}");
    }
}

#[test]
fn a_quickbooks_general_ledger_reads_twelve_months_of_records() {
    let b = book("quickbooks-general-ledger.csv");
    let records = by_id(&b);
    assert_eq!(records.len(), 111);
    assert_eq!(b.skipped, BTreeMap::from([("Journal Entry".to_owned(), 4)]));
    let months: BTreeSet<&str> = records
        .values()
        .map(|r| &r["occurred_at"].as_str().unwrap()[..7])
        .collect();
    assert_eq!(months.len(), 12);
    assert_eq!(
        records["invoice-1001-2025-11-01"],
        json!({"type": "invoice", "external_id": "invoice-1001-2025-11-01", "occurred_at": "2025-11-01",
               "amount_minor": 1_200_000, "currency": "USD",
               "counterparty": {"name": "Brightfen Labs Inc.", "external_id": "brightfen-labs-inc"}})
    );
    let kinds: BTreeMap<&str, usize> = records.values().fold(BTreeMap::new(), |mut m, r| {
        *m.entry(r["type"].as_str().unwrap()).or_default() += 1;
        m
    });
    assert_eq!(
        kinds,
        BTreeMap::from([
            ("bill", 12),
            ("bill_payment", 12),
            ("invoice", 24),
            ("payment", 60),
            ("refund", 1),
            ("transfer", 2)
        ])
    );
    let deposit = |records: &[Value]| {
        records
            .iter()
            .find(|r| r["occurred_at"] == "2025-11-23")
            .unwrap()["amount_minor"]
            .clone()
    };
    assert_eq!(deposit(&b.records(cash)), json!(465_720));
    assert_eq!(deposit(&b.records(|_| false)), json!(480_000));
    let rent = records
        .values()
        .find(|r| r["counterparty"]["name"] == "Harbor Lane Properties")
        .unwrap();
    assert_eq!(rent["amount_minor"], -450_000);
}

#[test]
fn a_xero_general_ledger_reads_twelve_months_of_records() {
    let b = book("xero-general-ledger.csv");
    let records = by_id(&b);
    assert_eq!(records.len(), 123);
    assert_eq!(
        b.skipped,
        BTreeMap::from([("Manual Journal".to_owned(), 4)])
    );
    assert_eq!(
        records["receivable-payment-inv-0001-2025-11-14"]["amount_minor"],
        1_200_000
    );
    let payout = records
        .values()
        .find(|r| r["type"] == "transfer" && r["occurred_at"] == "2025-11-23")
        .unwrap();
    assert_eq!(payout["amount_minor"], 465_720);
    assert!(payout.get("counterparty").is_none());
    assert_eq!(
        b.accounts
            .iter()
            .map(|a| a.name.as_str())
            .collect::<Vec<_>>(),
        [
            "Accounts Payable",
            "Accounts Receivable",
            "Business Bank Account",
            "Customer Refunds",
            "Hosting",
            "Rent",
            "Sales",
            "Savings Account",
            "Stripe Fees",
            "Stripe Holding Account"
        ]
    );
}

#[test]
fn the_general_ledger_and_the_journal_read_as_the_same_records() {
    for system in ["quickbooks", "xero"] {
        let gl = book(&format!("{system}-general-ledger.csv"));
        let journal = book(&format!("{system}-journal.csv"));
        assert_eq!(by_id(&gl), by_id(&journal), "{system}");
        assert_eq!(gl.skipped, journal.skipped, "{system}");
    }
}

#[test]
fn a_trial_balance_stands_at_its_day_and_nets_to_zero() {
    for name in ["quickbooks-trial-balance.csv", "xero-trial-balance.csv"] {
        let b = book(name);
        assert_eq!(b.as_of.unwrap().to_string(), "2026-10-31", "{name}");
        let net: i64 = b.accounts.iter().filter_map(|a| a.balance_minor).sum();
        assert_eq!((net, b.accounts.len()), (0, 9), "{name}");
    }
    let xero = book("xero-trial-balance.csv");
    let chart = book("xero-chart-of-accounts.csv");
    let names: BTreeSet<&str> = chart.accounts.iter().map(|a| a.name.as_str()).collect();
    assert!(
        xero.accounts
            .iter()
            .all(|a| names.contains(a.name.as_str())),
        "the trial balance names accounts as the chart does, codes left off"
    );
    let stripe = xero
        .accounts
        .iter()
        .find(|a| a.name == "Stripe Holding Account")
        .unwrap();
    assert_eq!(stripe.balance_minor, Some(-25_000));
}

#[test]
fn account_lists_carry_each_accounts_type() {
    for (name, account, kind) in [
        (
            "quickbooks-account-list.csv",
            "Stripe Clearing",
            "Other Current Assets",
        ),
        (
            "xero-chart-of-accounts.csv",
            "Business Bank Account",
            "Bank",
        ),
    ] {
        let b = book(name);
        assert_eq!(b.accounts.len(), 11, "{name}");
        let a = b.accounts.iter().find(|a| a.name == account).unwrap();
        assert_eq!((a.kind.as_str(), a.balance_minor), (kind, None), "{name}");
        assert_eq!(b.records(cash), Vec::<Value>::new());
    }
}

#[test]
fn reading_the_same_export_twice_gives_the_same_records() {
    for (name, ..) in FILES {
        assert_eq!(book(name).records(cash), book(name).records(cash), "{name}");
    }
}

#[test]
fn names_and_accounts_holding_long_digit_runs_are_masked() {
    let text = ",Date,Transaction Type,Num,Name,Memo/Description,Split,Amount,Balance\n\
                Operating 4410028871,,,,,,,,\n\
                ,01/05/2026,Deposit,,Parkway 123456789,,Sales,10.00,10.00\n\
                Sales,,,,,,,,\n\
                ,01/05/2026,Deposit,,Parkway 123456789,,Operating 4410028871,-10.00,-10.00\n";
    let b = read(text.as_bytes(), "USD").unwrap();
    let names: Vec<&str> = b.accounts.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(names, ["Operating ****8871", "Sales"]);
    let records = b.records(|a| a == "Operating ****8871");
    assert_eq!(records.len(), 1);
    assert_eq!(records[0]["counterparty"]["name"], "Parkway ****6789");
    assert_eq!(records[0]["amount_minor"], 1000);
}

#[test]
fn exports_quarter_cannot_read_are_refused_with_the_reason() {
    refused(
        "Date,Description,Amount\n01/02/2026,Coffee,-4.50\n",
        "no header",
    );
    refused(
        ",Date,Transaction Type,Num,Name,Memo/Description,Split,Amount,Balance\nChecking\n,2026.01.05,Deposit,,,,Sales,10.00,\n",
        "line 3: the date does not read as %m/%d/%Y",
    );
    refused(
        ",Date,Transaction Type,Num,Name,Memo/Description,Split,Amount,Balance\n,01/05/2026,Deposit,,,,Sales,10.00,\n",
        "line 2: no account heads this row",
    );
    refused(
        ",Date,Transaction Type,Num,Name,Memo/Description,Split,Amount,Balance\nChecking\n,01/05/2026,Deposit,,,,Sales,ten,\n",
        "line 3: the amount is not an amount Quarter can read",
    );
    refused(
        ",Date,Transaction Type,Num,Name,Memo/Description,Account,Debit,Credit\n,,,,,,Checking,10.00,\n",
        "line 2: the row continues no transaction",
    );
    refused(
        "Trial Balance\n\n,Debit,Credit\nChecking,10.00,\nSales,,10.00\n",
        "names the day it stands at",
    );
    refused(
        "Account,Type,Detail type\n",
        "no row after the header names an account",
    );
    // A UTF-16 byte order mark is named as UTF-16; other bytes that are not UTF-8 are said to be so.
    match read(&[0xff, 0xfe], "USD") {
        Err(e) => assert!(e.to_string().contains("UTF-16"), "{e}"),
        Ok(_) => panic!("read bytes that are not text"),
    }
    match read(&[0x41, 0xc3, 0x28], "USD") {
        Err(e) => assert!(e.to_string().contains("not UTF-8"), "{e}"),
        Ok(_) => panic!("read bytes that are not text"),
    }
    match read(&sample("quickbooks-journal.csv"), "US") {
        Err(e) => assert!(e.to_string().contains("--currency"), "{e}"),
        Ok(_) => panic!("read with a bad currency"),
    }
}

const QB_JOURNAL: &str = "Thimblequartz Inc.\nJournal\n\n,Date,Transaction Type,Num,Name,Memo/Description,Account,Debit,Credit\n";
const QB_LEDGER: &str = "Thimblequartz Inc.\nGeneral Ledger\n\n,Date,Transaction Type,Num,Name,Memo/Description,Split,Amount,Balance\n";

fn amounts(text: &str, bank: &str) -> Vec<(String, i64)> {
    read(text.as_bytes(), "USD")
        .unwrap()
        .records(|a| a == bank)
        .iter()
        .map(|r| {
            (
                r["external_id"].as_str().unwrap().to_owned(),
                r["amount_minor"].as_i64().unwrap(),
            )
        })
        .collect()
}

#[test]
fn a_bounced_payment_and_a_vendor_credit_carry_the_way_cash_moved() {
    let text = format!(
        "{QB_JOURNAL},11/14/2025,Payment,2001,Brightfen,,Mercury Checking,\"12,000.00\",\n\
         ,,,,,,Accounts Receivable (A/R),,\"12,000.00\"\n\
         ,11/20/2025,Payment,2001R,Brightfen,,Mercury Checking,,\"12,000.00\"\n\
         ,,,,,,Accounts Receivable (A/R),\"12,000.00\",\n\
         ,11/21/2025,Expense,,Harbor Lane,,Mercury Checking,50.00,\n\
         ,,,,,,Rent,,50.00\n\
         ,11/22/2025,Expense,,Harbor Lane,,Rent,\"4,500.00\",\n\
         ,,,,,,Mercury Checking,,\"4,500.00\"\n"
    );
    let got = amounts(&text, "Mercury Checking");
    let net: i64 = got.iter().map(|(_, v)| v).sum();
    assert_eq!(net, 5_000 - 450_000, "{got:?}");
    assert_eq!(got[1], ("payment-2001r-2025-11-20".to_owned(), -1_200_000));
}

#[test]
fn exports_that_do_not_balance_are_refused() {
    let gl = String::from_utf8(sample("quickbooks-general-ledger.csv")).unwrap();
    let lines: Vec<&str> = gl.lines().collect();
    let revenue_only = [&lines[..5], &lines[180..218]].concat().join("\n");
    refused(&revenue_only, "does not balance");
    refused(&lines[..120].join("\n"), "does not balance");
    refused(
        &format!(
            "{QB_JOURNAL},11/01/2025,Invoice,1001,Brightfen,,Accounts Receivable (A/R),\"12,000.00\",\n\
             ,,,,,,Subscription Revenue,,11.00\n"
        ),
        "line 5: the Invoice of 2025-11-01 number 1001 for Brightfen does not balance: debits of 12,000.00",
    );
}

// Debits that differ from credits are a finding about the books, not a broken file: the trial balance reads, and
// says by how much, as long as its total row agrees with its own rows.
#[test]
fn an_unbalanced_trial_balance_reads_and_says_by_how_much() {
    let b = read(
        b"Thimblequartz Inc.\nTrial Balance\n\"As of October 31, 2026\"\n\n,Debit,Credit\n\
          Mercury Checking,\"195,960.58\",\nSubscription Revenue,,1.00\nTOTAL,\"195,960.58\",1.00\n",
        "USD",
    )
    .unwrap();
    assert_eq!(b.accounts.len(), 2);
    assert_eq!(b.out_of_balance_minor, 19_595_958);
    assert_eq!(b.notes, Vec::<String>::new());
    assert_eq!(
        super::out_of_balance(b.out_of_balance_minor, &b.currency).as_deref(),
        Some("debits exceed credits by 195,959.58 USD")
    );
    assert_eq!(
        super::out_of_balance(-150, "USD").as_deref(),
        Some("credits exceed debits by 1.50 USD")
    );
    assert_eq!(super::out_of_balance(0, "USD"), None);
}

// A trial balance with no total row still reads: its rows are added up, and the reading says so.
#[test]
fn a_trial_balance_with_no_total_row_reads_with_a_note() {
    let text = aging_text(XERO_US_TB);
    let total = text.lines().find(|l| l.starts_with("Total,")).unwrap();
    let b = aging(&text.replace(&format!("{total}\n"), ""));
    assert_eq!(b.accounts.len(), 12);
    assert_eq!(b.notes, [super::NO_TOTAL_ROW]);
    assert_eq!(b.out_of_balance_minor, 0);
    // And with its total row, no note.
    assert_eq!(aging(&text).notes, Vec::<String>::new());
}

#[test]
fn accounts_named_like_a_summary_row_are_kept() {
    let ledger = format!(
        "{QB_LEDGER}Chase Business,,,,,,,,\n\
         ,11/01/2025,Deposit,,,,Opening Balance Equity,\"10,000.00\",\"10,000.00\"\n\
         Total for Chase Business,,,,,,,\"$10,000.00\",\n\
         Opening Balance Equity,,,,,,,,\n\
         ,11/01/2025,Deposit,,,,Chase Business,\"-10,000.00\",\"-10,000.00\"\n\
         Total for Opening Balance Equity,,,,,,,\"$-10,000.00\",\nTOTAL,,,,,,,0.00,\n"
    );
    let journal = format!(
        "{QB_JOURNAL},11/01/2025,Deposit,D1,,,Chase Business,\"10,000.00\",\n\
         ,,,,,,Opening Balance Equity,,\"10,000.00\"\n"
    );
    for text in [&ledger, &journal] {
        let b = read(text.as_bytes(), "USD").unwrap();
        let names: Vec<&str> = b.accounts.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["Chase Business", "Opening Balance Equity"]);
        assert_eq!(
            b.records(|a| a == "Chase Business")[0]["amount_minor"],
            1_000_000
        );
    }
    let tb = read(
        b"Trial Balance\n\"As of October 31, 2026\"\n\n,Debit,Credit\nTotal Rewards Payable,,5.00\nChecking,5.00,\nTOTAL,5.00,5.00\n",
        "USD",
    )
    .unwrap();
    assert_eq!(tb.accounts[0].name, "Total Rewards Payable");
}

#[test]
fn same_day_transactions_alike_but_for_amount_stay_apart_in_a_general_ledger() {
    let ledger = format!(
        "{QB_LEDGER}Mercury Checking,,,,,,,,\n\
         ,11/02/2025,Expense,,Harbor Lane,,Rent,\"-4,500.00\",\"-4,500.00\"\n\
         ,11/02/2025,Expense,,Harbor Lane,,Rent,-100.00,\"-4,600.00\"\n\
         Rent,,,,,,,,\n\
         ,11/02/2025,Expense,,Harbor Lane,,Mercury Checking,\"4,500.00\",\"4,500.00\"\n\
         ,11/02/2025,Expense,,Harbor Lane,,Mercury Checking,100.00,\"4,600.00\"\n"
    );
    let journal = format!(
        "{QB_JOURNAL},11/02/2025,Expense,,Harbor Lane,,Rent,\"4,500.00\",\n\
         ,,,,,,Mercury Checking,,\"4,500.00\"\n\
         ,11/02/2025,Expense,,Harbor Lane,,Rent,100.00,\n\
         ,,,,,,Mercury Checking,,100.00\n"
    );
    let gl = amounts(&ledger, "Mercury Checking");
    assert_eq!(gl.len(), 2, "{gl:?}");
    assert_eq!(gl, amounts(&journal, "Mercury Checking"));
}

#[test]
fn a_trial_balance_is_known_by_its_title_not_its_first_header() {
    let b = read(
        b"Thimblequartz Inc.\nTrial Balance\n\"As of October 31, 2026\"\n\nAccount,Debit,Credit\nChecking,10.00,\nSales,,10.00\n",
        "USD",
    )
    .unwrap();
    assert_eq!(b.system, System::QuickBooks);
    refused(
        "Trial Balance\n\"As at October 31, 2026\"\n\nAccount,Debit,Credit\nChecking,10.00,\nSales,,10.00\n",
        "names the day it stands at",
    );
}

#[test]
fn skipped_transaction_types_are_masked() {
    let b = read(
        format!(
            "{QB_JOURNAL},11/01/2025,Payroll 123456789,1,Acme,,Cash,10.00,\n,,,,,,Wages,,10.00\n"
        )
        .as_bytes(),
        "USD",
    )
    .unwrap();
    assert_eq!(
        b.skipped,
        BTreeMap::from([("Payroll ****6789".to_owned(), 1)])
    );
}

#[test]
fn every_transaction_keeps_its_balanced_lines_and_they_sum_to_the_trial_balance() {
    for (ledger, trial) in [
        (
            "quickbooks-general-ledger.csv",
            "quickbooks-trial-balance.csv",
        ),
        ("quickbooks-journal.csv", "quickbooks-trial-balance.csv"),
        ("xero-general-ledger.csv", "xero-trial-balance.csv"),
        ("xero-journal.csv", "xero-trial-balance.csv"),
    ] {
        let b = book(ledger);
        let mut entries: BTreeMap<&str, i64> = BTreeMap::new();
        let mut accounts: BTreeMap<&str, i64> = BTreeMap::new();
        for p in &b.postings {
            *entries.entry(&p.entry).or_default() += p.amount_minor;
            *accounts.entry(&p.account).or_default() += p.amount_minor;
        }
        assert!(entries.values().all(|v| *v == 0), "{ledger}");
        let records: BTreeSet<String> = by_id(&b).into_keys().collect();
        let skipped: usize = b.skipped.values().sum();
        assert_eq!(entries.len(), records.len() + skipped, "{ledger}");
        for a in book(trial).accounts {
            let held = accounts.get(a.name.as_str()).copied().unwrap_or(0);
            assert_eq!(Some(held), a.balance_minor, "{ledger} {}", a.name);
        }
    }
}

const QB_LIST: &str = "Thimblequartz Inc.\nTransaction List by Date\n\n\
    ,Date,Transaction Type,Num,Posting,Name,Memo/Description,Account,Split,Amount\n";

#[test]
fn a_transaction_list_with_a_split_row_is_read_one_row_per_transaction_and_gives_no_ledger_lines() {
    let text = format!(
        "{QB_LIST},10/01/2026,Expense,,Yes,Harbor Lane,,Mercury Checking,Rent,\"-4,500.00\"\n\
         ,10/03/2026,Payment,2001,Yes,Brightfen Labs Inc.,,Mercury Checking,Accounts Receivable (A/R),\"12,000.00\"\n\
         ,10/05/2026,Bill,1001,Yes,Alder & Finch,,Accounts Payable (A/P),-Split-,\"-2,730.65\"\n\
         TOTAL,,,,,,,,,\"4,769.35\"\n"
    );
    let b = read(text.as_bytes(), "USD").unwrap();
    assert_eq!(
        (b.system, b.report),
        (System::QuickBooks, Report::TransactionList)
    );
    assert!(b.postings.is_empty() && b.one_side);
    assert_eq!(b.span, Some((date!(2026 - 10 - 01), date!(2026 - 10 - 05))));
    let got: Vec<(String, i64)> = b
        .records(cash)
        .iter()
        .map(|r| {
            (
                r["external_id"].as_str().unwrap().to_owned(),
                r["amount_minor"].as_i64().unwrap(),
            )
        })
        .collect();
    assert_eq!(got.len(), 3, "{got:?}");
    assert_eq!(got[0].1, -450_000);
    assert_eq!(got[1], ("payment-2001-2026-10-03".to_owned(), 1_200_000));
    assert_eq!(got[2], ("bill-1001".to_owned(), 273_065));
    refused(
        &format!("{QB_LIST},10/01/2026,Expense,,Yes,Harbor Lane,,,Rent,\"-4,500.00\"\n"),
        "line 5: no account heads this row (column \"account\"); export the list with the Account column",
    );
}

#[test]
fn a_transaction_list_naming_every_split_gives_the_general_ledger_s_lines() {
    let list = format!(
        "{QB_LIST},10/01/2026,Expense,,Yes,Harbor Lane,,Mercury Checking,Rent,\"-4,500.00\"\n\
         ,10/03/2026,Payment,2001,Yes,Brightfen Labs Inc.,,Mercury Checking,Accounts Receivable (A/R),\"12,000.00\"\n"
    );
    let ledger = format!(
        "{QB_LEDGER}Mercury Checking,,,,,,,,\n\
         ,10/01/2026,Expense,,Harbor Lane,,Rent,\"-4,500.00\",\"-4,500.00\"\n\
         ,10/03/2026,Payment,2001,Brightfen Labs Inc.,,Accounts Receivable (A/R),\"12,000.00\",\"7,500.00\"\n\
         Rent,,,,,,,,\n\
         ,10/01/2026,Expense,,Harbor Lane,,Mercury Checking,\"4,500.00\",\"4,500.00\"\n\
         Accounts Receivable (A/R),,,,,,,,\n\
         ,10/03/2026,Payment,2001,Brightfen Labs Inc.,,Mercury Checking,\"-12,000.00\",\"-12,000.00\"\n"
    );
    let lines = |text: &str| {
        let b = read(text.as_bytes(), "USD").unwrap();
        let mut got: Vec<(String, String, i64)> = b
            .postings
            .iter()
            .map(|p| (p.entry.clone(), p.account.clone(), p.amount_minor))
            .collect();
        got.sort();
        (b.report, b.span, got)
    };
    let (report, span, got) = lines(&list);
    assert_eq!(report, Report::TransactionList);
    assert_eq!(got.len(), 4, "{got:?}");
    assert_eq!((span, got), (lines(&ledger).1, lines(&ledger).2));
}

#[test]
fn the_newer_general_ledger_heads_its_sections_in_the_distribution_account_column() {
    let newer = "Thimblequartz Inc.\nGeneral Ledger\n\n\
        Distribution account,Transaction date,Transaction type,Num,Name,Memo/Description,Split account,Amount,Balance\n\
        Mercury Checking,,,,,,,,\n\
        ,10/01/2026,Expense,,Harbor Lane,,Rent,\"-4,500.00\",\"-4,500.00\"\n\
        ,10/03/2026,Payment,2001,Brightfen Labs Inc.,,Accounts Receivable (A/R),\"12,000.00\",\"7,500.00\"\n\
        Total for Mercury Checking,,,,,,,\"7,500.00\",\n\
        Rent,,,,,,,,\n\
        ,10/01/2026,Expense,,Harbor Lane,,Mercury Checking,\"4,500.00\",\"4,500.00\"\n\
        Accounts Receivable (A/R),,,,,,,,\n\
        ,10/03/2026,Payment,2001,Brightfen Labs Inc.,,Mercury Checking,\"-12,000.00\",\"-12,000.00\"\n";
    let classic = format!(
        "{QB_LEDGER}Mercury Checking,,,,,,,,\n\
         ,10/01/2026,Expense,,Harbor Lane,,Rent,\"-4,500.00\",\"-4,500.00\"\n\
         ,10/03/2026,Payment,2001,Brightfen Labs Inc.,,Accounts Receivable (A/R),\"12,000.00\",\"7,500.00\"\n\
         Rent,,,,,,,,\n\
         ,10/01/2026,Expense,,Harbor Lane,,Mercury Checking,\"4,500.00\",\"4,500.00\"\n\
         Accounts Receivable (A/R),,,,,,,,\n\
         ,10/03/2026,Payment,2001,Brightfen Labs Inc.,,Mercury Checking,\"-12,000.00\",\"-12,000.00\"\n"
    );
    let b = read(newer.as_bytes(), "USD").unwrap();
    assert_eq!(b.report, Report::GeneralLedger);
    assert_eq!(b.postings.len(), 4);
    let got = amounts(newer, "Mercury Checking");
    assert_eq!(got.len(), 2, "{got:?}");
    assert_eq!(got, amounts(&classic, "Mercury Checking"));
    refused(
        "Thimblequartz Inc.\nGeneral Ledger\n\n,Date,Transaction Type,Num,Name,Memo/Description,Split,Balance\n\
         Mercury Checking,,,,,,,\n",
        "the header has no Amount column, nor Debit and Credit",
    );
}

// A ledger whose payroll account has two sub-accounts, as a heading with indented children or by full name,
// and a row of the parent's own after them.
fn nested_ledger(nested: bool, parent_total: &str) -> String {
    let (wages, taxes) = if nested {
        ("   Wages", "   Taxes")
    } else {
        ("Payroll Expenses:Wages", "Payroll Expenses:Taxes")
    };
    let total = |name: &str| format!("{}Total for {name},,,,,,,", if nested { "   " } else { "" });
    [
        "Thimblequartz Inc.,,,,,,,,".to_owned(),
        "General Ledger,,,,,,,,".into(),
        ",Date,Transaction Type,Num,Name,Memo/Description,Split,Amount,Balance".into(),
        "Mercury Checking,,,,,,,,".into(),
        ",10/15/2026,Expense,,Gusto,,Payroll Expenses:Wages,\"-5,000.00\",\"-5,000.00\"".into(),
        ",10/15/2026,Expense,,IRS,,Payroll Expenses:Taxes,-400.00,\"-5,400.00\"".into(),
        ",10/16/2026,Expense,4,ADP,,Payroll Expenses,-75.00,\"-5,475.00\"".into(),
        "Total for Mercury Checking,,,,,,,\"-$5,475.00\",".into(),
        "Payroll Expenses,,,,,,,,".into(),
        format!("{taxes},,,,,,,,"),
        ",10/15/2026,Expense,,IRS,,Mercury Checking,400.00,400.00".into(),
        format!("{}\"$400.00\",", total("Taxes")),
        format!("{wages},,,,,,,,"),
        ",10/15/2026,Expense,,Gusto,,Mercury Checking,\"5,000.00\",\"5,000.00\"".into(),
        format!("{}\"$5,000.00\",", total("Wages")),
        ",10/16/2026,Expense,4,ADP,,Mercury Checking,75.00,75.00".into(),
        format!("{parent_total},,,,,,,\"$5,475.00\","),
    ]
    .join("\n")
        + "\n"
}

// Each Total row of the file, by the account it names, in minor units.
fn file_totals(text: &str) -> BTreeMap<String, i64> {
    text.lines()
        .filter_map(|l| {
            let cells: Vec<&str> = l.splitn(8, ',').collect();
            let name = cells[0].trim().strip_prefix("Total for ")?;
            let name = name.strip_suffix(" with sub-accounts").unwrap_or(name);
            let amount: String = cells[7]
                .chars()
                .filter(|c| c.is_ascii_digit() || *c == '-')
                .collect();
            Some((name.to_owned(), amount.parse().unwrap()))
        })
        .collect()
}

#[test]
fn a_ledger_with_sub_accounts_reads_each_under_its_full_name_and_sums_to_its_totals() {
    for nested in [true, false] {
        for parent in [
            "Total for Payroll Expenses",
            "Total for Payroll Expenses with sub-accounts",
        ] {
            let text = nested_ledger(nested, parent);
            let b =
                read(text.as_bytes(), "USD").unwrap_or_else(|e| panic!("{nested} {parent}: {e}"));
            assert_eq!(b.report, Report::GeneralLedger);
            let totals = file_totals(&text);
            assert_eq!(totals.len(), 4);
            for (name, total) in &totals {
                let read: i64 = b
                    .postings
                    .iter()
                    .filter(|p| {
                        let a = p.account.as_str();
                        a == name
                            || a.starts_with(&format!("{name}:"))
                            || a.ends_with(&format!(":{name}"))
                    })
                    .map(|p| p.amount_minor)
                    .sum();
                assert_eq!(read, *total, "{nested} {parent} {name}");
            }
            assert!(
                b.postings
                    .iter()
                    .any(|p| p.account == "Payroll Expenses:Taxes")
            );
            assert_eq!(b.entries.len(), 3);
        }
    }
}

// Sales receipts into the clearing account as (date, num, customer, amount).
fn receipts(rows: &[(&str, &str, &str, &str)]) -> Book {
    let mut text = QB_JOURNAL.to_owned();
    for (day, num, name, amount) in rows {
        let _ = write!(
            text,
            ",{day},Sales Receipt,{num},{name},,Stripe Clearing,{amount},\n,,,,,,Subscription Revenue,,{amount}\n"
        );
    }
    read(text.as_bytes(), "USD").unwrap()
}

fn settled(b: &mut Book, held: &[Value]) -> (Vec<String>, BTreeSet<String>) {
    let mut records = b.records(cash);
    b.settle(&mut records, held, &BTreeMap::new());
    let ids = records
        .iter()
        .map(|r| r["external_id"].as_str().unwrap().to_owned())
        .collect();
    (ids, b.postings.iter().map(|p| p.entry.clone()).collect())
}

#[test]
fn a_number_reused_on_another_day_is_another_record_and_one_held_by_its_number_alone_stays_one() {
    let sep = [
        ("09/03/2026", "1fhtea01", "Customer 9-1", "299.28"),
        ("09/04/2026", "1fhtea02", "Customer 9-2", "249.05"),
    ];
    let (ids, entries) = settled(&mut receipts(&sep), &[]);
    let dated = [
        "sales-receipt-1fhtea01-2026-09-03",
        "sales-receipt-1fhtea02-2026-09-04",
    ];
    assert_eq!(
        (ids, entries),
        (
            dated.map(String::from).to_vec(),
            dated.map(String::from).into()
        )
    );
    let oct = [("10/02/2026", "1fhtea01", "Customer 10-1", "359.99")];
    let (ids, _) = settled(&mut receipts(&oct), &[]);
    assert_eq!(ids, ["sales-receipt-1fhtea01-2026-10-02"]);
    let held: Vec<Value> = [("1fhtea01", "2026-09-03"), ("1fhtea02", "2026-09-04")]
        .iter()
        .map(|(num, day)| {
            json!({"type": "payment", "external_id": format!("sales-receipt-{num}"), "occurred_at": day,
                   "amount_minor": 1, "currency": "USD"})
        })
        .collect();
    let old = ["sales-receipt-1fhtea01", "sales-receipt-1fhtea02"];
    let (ids, entries) = settled(&mut receipts(&sep), &held);
    assert_eq!(
        (ids, entries),
        (old.map(String::from).to_vec(), old.map(String::from).into())
    );
    let (ids, _) = settled(&mut receipts(&oct), &held);
    assert_eq!(ids, ["sales-receipt-1fhtea01-2026-10-02"]);
}

#[test]
fn a_re_export_that_moves_a_receipts_date_updates_it_in_place() {
    let sep = [
        ("09/03/2026", "1fhtea01", "Customer 9-1", "299.28"),
        ("09/04/2026", "1fhtea02", "Customer 9-2", "249.05"),
    ];
    let mut first = receipts(&sep);
    let held = first.records(cash);
    first.settle(&mut held.clone(), &[], &BTreeMap::new());
    let moved = [sep[0], ("09/05/2026", "1fhtea02", "Customer 9-2", "249.05")];
    let kept = [
        "sales-receipt-1fhtea01-2026-09-03",
        "sales-receipt-1fhtea02-2026-09-04",
    ];
    let (ids, entries) = settled(&mut receipts(&moved), &held);
    assert_eq!(
        (ids, entries),
        (
            kept.map(String::from).to_vec(),
            kept.map(String::from).into()
        )
    );
    let old: Vec<Value> = [("1fhtea01", "2026-09-03"), ("1fhtea02", "2026-09-04")]
        .iter()
        .map(|(num, day)| {
            json!({"type": "payment", "external_id": format!("sales-receipt-{num}"), "occurred_at": day,
                   "amount_minor": 1, "currency": "USD"})
        })
        .collect();
    let (ids, _) = settled(&mut receipts(&moved), &old);
    assert_eq!(ids, ["sales-receipt-1fhtea01", "sales-receipt-1fhtea02"]);
    let oct = [("10/02/2026", "1fhtea02", "Customer 10-2", "249.05")];
    let (ids, _) = settled(&mut receipts(&oct), &held);
    assert_eq!(ids, ["sales-receipt-1fhtea02-2026-10-02"]);
}

// Each entry's postings by account, to see which rows were paired.
fn entries(b: &Book) -> BTreeSet<Vec<(String, i64)>> {
    let mut by: BTreeMap<&str, Vec<(String, i64)>> = BTreeMap::new();
    for p in &b.postings {
        by.entry(&p.entry)
            .or_default()
            .push((p.account.clone(), p.amount_minor));
    }
    by.into_values().collect()
}

fn pair(a: (&str, i64), b: (&str, i64)) -> Vec<(String, i64)> {
    let mut v = vec![(a.0.to_owned(), a.1), (b.0.to_owned(), b.1)];
    v.sort();
    v
}

#[test]
fn same_day_transfers_with_no_number_or_name_pair_by_their_split_account() {
    let ledger = format!(
        "{QB_LEDGER}Chase Payroll Checking,,,,,,,,\n\
         ,10/14/2026,Transfer,,,,Mercury Checking,\"20,000.00\",\"20,000.00\"\n\
         Total for Chase Payroll Checking,,,,,,,\"$20,000.00\",\n\
         Mercury Checking,,,,,,,,\n\
         ,10/14/2026,Transfer,,,,Stripe Clearing,\"3,381.27\",\"3,381.27\"\n\
         ,10/14/2026,Transfer,,,,Chase Payroll Checking,\"-20,000.00\",\"-16,618.73\"\n\
         Total for Mercury Checking,,,,,,,\"$-16,618.73\",\n\
         Stripe Clearing,,,,,,,,\n\
         ,10/14/2026,Transfer,,,,Mercury Checking,\"-3,381.27\",\"-3,381.27\"\n\
         Total for Stripe Clearing,,,,,,,\"$-3,381.27\",\nTOTAL,,,,,,,0.00,\n"
    );
    let b = read(ledger.as_bytes(), "USD").unwrap();
    assert_eq!(
        entries(&b),
        [
            pair(
                ("Chase Payroll Checking", 2_000_000),
                ("Mercury Checking", -2_000_000)
            ),
            pair(("Mercury Checking", 338_127), ("Stripe Clearing", -338_127)),
        ]
        .into()
    );
    let split = format!(
        "{QB_LEDGER}Mercury Checking,,,,,,,,\n\
         ,10/14/2026,Deposit,,,,-Split-,500.00,500.00\n\
         ,10/14/2026,Deposit,,,,Sales,200.00,700.00\n\
         Sales,,,,,,,,\n\
         ,10/14/2026,Deposit,,,,Mercury Checking,-200.00,-200.00\n\
         ,10/14/2026,Deposit,,,,Mercury Checking,-300.00,-500.00\n\
         Interest Earned,,,,,,,,\n\
         ,10/14/2026,Deposit,,,,Mercury Checking,-200.00,-200.00\n"
    );
    let b = read(split.as_bytes(), "USD").unwrap();
    assert_eq!(b.postings.iter().map(|p| p.amount_minor).sum::<i64>(), 0);
    assert!(
        entries(&b).contains(&pair(("Mercury Checking", 20_000), ("Sales", -20_000))),
        "{:?}",
        entries(&b)
    );
}

#[test]
fn same_day_xero_transfers_pair_by_their_amounts() {
    let ledger = "Account Transactions\nThimblequartz Ltd\nFor the period 1 October 2026 to 31 October 2026\n\n\
                  Date,Source,Contact,Description,Reference,Debit,Credit,Running Balance\n\
                  Business Bank Account\n\
                  14 Oct 2026,Bank Transfer,,Bank Transfer,,\"3,381.27\",,\"3,381.27\"\n\
                  14 Oct 2026,Bank Transfer,,Bank Transfer,,,\"20,000.00\",\"-16,618.73\"\n\
                  Payroll Account\n\
                  14 Oct 2026,Bank Transfer,,Bank Transfer,,\"20,000.00\",,\"20,000.00\"\n\
                  Stripe Clearing\n\
                  14 Oct 2026,Bank Transfer,,Bank Transfer,,,\"3,381.27\",\"-3,381.27\"\n";
    let b = read(ledger.as_bytes(), "GBP").unwrap();
    assert_eq!(
        entries(&b),
        [
            pair(
                ("Business Bank Account", 338_127),
                ("Stripe Clearing", -338_127)
            ),
            pair(
                ("Business Bank Account", -2_000_000),
                ("Payroll Account", 2_000_000)
            ),
        ]
        .into()
    );
}

#[test]
fn two_same_day_xero_receipts_from_one_contact_stay_two_transactions() {
    let ledger = "Account Transactions\nThimblequartz Ltd\nFor the period 1 October 2026 to 31 October 2026\n\n\
                  Date,Source,Contact,Description,Reference,Debit,Credit,Running Balance\n\
                  Business Bank Account\n\
                  12 Oct 2026,Receive Money,Thorndale,Receive Money,,\"5,881.04\",,\"5,881.04\"\n\
                  Stripe Clearing\n\
                  12 Oct 2026,Receive Money,Thorndale,Stripe sale,,122.13,,122.13\n\
                  Sales\n\
                  12 Oct 2026,Receive Money,Thorndale,Stripe sale,,,122.13,-122.13\n\
                  Consulting Income\n\
                  12 Oct 2026,Receive Money,Thorndale,Receive Money,,,\"5,881.04\",\"-5,881.04\"\n";
    let b = read(ledger.as_bytes(), "GBP").unwrap();
    assert_eq!(
        entries(&b),
        [
            pair(
                ("Business Bank Account", 588_104),
                ("Consulting Income", -588_104)
            ),
            pair(("Sales", -12_213), ("Stripe Clearing", 12_213)),
        ]
        .into()
    );
}

#[test]
fn a_ledger_that_really_does_not_balance_names_the_transaction_its_sides_and_their_difference() {
    let ledger = format!(
        "{QB_LEDGER}Mercury Checking,,,,,,,,\n\
         ,10/14/2026,Transfer,,,,Stripe Clearing,\"3,381.27\",\"3,381.27\"\n\
         Stripe Clearing,,,,,,,,\n\
         ,10/14/2026,Transfer,,,,Mercury Checking,\"-3,000.00\",\"-3,000.00\"\n"
    );
    refused(
        &ledger,
        "line 6: the Transfer of 2026-10-14 does not balance: debits of 3,381.27 to Mercury Checking and \
         credits of 3,000.00 to Stripe Clearing are 381.27 apart; export the whole report for every account, \
         or correct the transaction in the books",
    );
}

fn postings(b: &Book) -> Vec<(String, String, i64)> {
    b.postings
        .iter()
        .map(|p| (p.entry.clone(), p.account.clone(), p.amount_minor))
        .collect()
}

#[test]
fn a_report_footer_is_counted_and_never_read_as_an_entry() {
    let footers = [
        (
            "\n,TOTAL,,,,,,\"$9.00\",\"$9.00\"\n\n\nAccrual basis Sunday, November 29, 2026 09:14 AM GMT-08:00\n",
            2,
        ),
        (
            "\nTOTAL\n\nCash Basis\nSunday, November 29, 2026 09:14 AM GMT-08:00\n\n",
            3,
        ),
        ("\nAccrual Basis Monday, November 30, 2026 07:02 PM\n", 1),
    ];
    for (name, ..) in FILES {
        let plain = book(name);
        for (footer, n) in footers {
            let text = String::from_utf8(sample(name)).unwrap() + footer;
            let b = read(text.as_bytes(), "USD").unwrap();
            assert_eq!(b.footer_rows, plain.footer_rows + n, "{name} {footer:?}");
            assert_eq!(postings(&b), postings(&plain), "{name}");
            assert_eq!(b.records(cash), plain.records(cash), "{name}");
            let accounts = |b: &Book| {
                b.accounts
                    .iter()
                    .map(|a| (a.name.clone(), a.balance_minor))
                    .collect::<Vec<_>>()
            };
            assert_eq!(accounts(&b), accounts(&plain), "{name}");
        }
    }
}

#[test]
fn a_malformed_row_before_or_inside_a_footer_is_still_refused() {
    let journal = String::from_utf8(sample("xero-journal.csv")).unwrap();
    for tail in [
        "99,45 Nov 2026,Spend Money,,,Rent,,1.00,\nAccrual basis Sunday, November 29, 2026 09:14 AM GMT-08:00\n",
        "Accrual basis Sunday, November 29, 2026 09:14 AM GMT-08:00\n99,45 Nov 2026,Spend Money,,,Rent,,1.00,\n",
    ] {
        refused(&(journal.clone() + tail), "the date does not read");
    }
}

#[test]
fn the_last_accounts_total_is_its_section_not_the_report_footer() {
    let plain = book("quickbooks-general-ledger.csv");
    let text = String::from_utf8(sample("quickbooks-general-ledger.csv")).unwrap()
        + "\n\n\"Accrual basis Sunday, November 29, 2026 05:58 PM GMT-08:00\"\n";
    let footed = read(text.as_bytes(), "USD").unwrap();
    assert_eq!((plain.footer_rows, footed.footer_rows), (1, 2));
    assert_eq!(postings(&footed), postings(&plain));
}

#[test]
fn a_ledger_with_no_entry_reads_as_the_period_its_title_states() {
    let quiet = |title: &str| {
        let text = format!(
            "Thimblequartz Inc.\nGeneral Ledger\n{title}\n\n,Date,Transaction Type,Num,Name,Memo/Description,\
             Split,Amount,Balance\nTOTAL,,,,,,,0.00,\n"
        );
        read(text.as_bytes(), "USD").map(|b| (b.entries.len(), b.postings.len(), b.span))
    };
    let april = Some((date!(2026 - 04 - 01), date!(2026 - 04 - 30)));
    for title in [
        "April 2026",
        "April 1 - April 30, 2026",
        "April 1, 2026 - April 30, 2026",
        "1 April 2026 to 30 April 2026",
        "April 1-30, 2026",
        "\"April 1-30, 2026\"",
    ] {
        assert_eq!(quiet(title).unwrap(), (0, 0, april), "{title}");
    }
    assert_eq!(
        quiet("February 2028").unwrap().2,
        Some((date!(2028 - 02 - 01), date!(2028 - 02 - 29)))
    );
    let modern = "Harrow Lane Ceramics\nGeneral Ledger\n\"August 1-31, 2026\"\n\nDistribution account,Transaction date,\
        Transaction type,Num,Name,Memo/Description,Split account,Debit,Credit,Balance\n";
    assert_eq!(
        read(modern.as_bytes(), "USD").unwrap().span,
        Some((date!(2026 - 08 - 01), date!(2026 - 08 - 31)))
    );
    let e = quiet("All Dates").err().unwrap().to_string();
    assert!(e.contains("its title names no period"), "{e}");
}

// One invented month: each row is (account heading, date, type, num, name, split, amount with debits positive).
const MONTH: [(&str, &str, &str, &str, &str, &str, i64); 12] = [
    (
        "Harbor Checking",
        "11/06/2026",
        "Deposit",
        "",
        "Card Processor",
        "Card Clearing",
        7760,
    ),
    (
        "Harbor Checking",
        "11/09/2026",
        "Bill Payment (Check)",
        "3301",
        "Brookfield Clay",
        "Accounts Payable (A/P)",
        -12000,
    ),
    (
        "Card Clearing",
        "11/02/2026",
        "Sales Receipt",
        "1201",
        "Wren Ashby",
        "Pottery Sales",
        8000,
    ),
    (
        "Card Clearing",
        "11/05/2026",
        "Expense",
        "",
        "Card Processor",
        "Card Fees",
        -240,
    ),
    (
        "Card Clearing",
        "11/06/2026",
        "Deposit",
        "",
        "Card Processor",
        "Harbor Checking",
        -7760,
    ),
    (
        "Card Clearing",
        "11/10/2026",
        "Refund Receipt",
        "R-4",
        "Wren Ashby",
        "Pottery Sales",
        -1500,
    ),
    (
        "Accounts Payable (A/P)",
        "11/03/2026",
        "Bill",
        "KS-9",
        "Brookfield Clay",
        "Kiln Supplies",
        -12000,
    ),
    (
        "Accounts Payable (A/P)",
        "11/09/2026",
        "Bill Payment (Check)",
        "3301",
        "Brookfield Clay",
        "Harbor Checking",
        12000,
    ),
    (
        "Pottery Sales",
        "11/02/2026",
        "Sales Receipt",
        "1201",
        "Wren Ashby",
        "Card Clearing",
        -8000,
    ),
    (
        "Pottery Sales",
        "11/10/2026",
        "Refund Receipt",
        "R-4",
        "Wren Ashby",
        "Card Clearing",
        1500,
    ),
    (
        "Kiln Supplies",
        "11/03/2026",
        "Bill",
        "KS-9",
        "Brookfield Clay",
        "Accounts Payable (A/P)",
        12000,
    ),
    (
        "Card Fees",
        "11/05/2026",
        "Expense",
        "",
        "Card Processor",
        "Card Clearing",
        240,
    ),
];
const TYPES: [(&str, &str); 6] = [
    ("Harbor Checking", "Bank"),
    ("Card Clearing", "Bank"),
    ("Accounts Payable (A/P)", "Accounts payable (A/P)"),
    ("Pottery Sales", "Income"),
    ("Kiln Supplies", "Cost of Goods Sold"),
    ("Card Fees", "Expenses"),
];

#[derive(Clone, Copy)]
enum Written {
    DebitsPositive,
    OwnSense,
    DebitCredit,
    OwnSenseAndDebitCredit,
}

fn major(v: i64) -> String {
    format!(
        "{}{}.{:02}",
        if v < 0 { "-" } else { "" },
        v.abs() / 100,
        v.abs() % 100
    )
}

// The month as the newer QuickBooks Online view writes its general ledger.
fn month(written: Written) -> String {
    let credit_side = |a: &str| ["Accounts Payable (A/P)", "Pottery Sales"].contains(&a);
    let head = match written {
        Written::DebitsPositive | Written::OwnSense => "Amount",
        Written::DebitCredit => "Debit,Credit",
        Written::OwnSenseAndDebitCredit => "Amount,Debit,Credit",
    };
    let mut out = format!(
        "Ferncliff Pottery\nGeneral Ledger\n\"November 1-30, 2026\"\n\nDistribution account,Transaction date,\
         Transaction type,Num,Name,Memo/Description,Split account,{head},Balance\n"
    );
    let mut open = "";
    for (account, day, kind, num, name, split, v) in MONTH {
        if account != open {
            if !open.is_empty() {
                let _ = writeln!(out, "Total for {open}");
            }
            let _ = writeln!(out, "{account}");
            open = account;
        }
        let own = if credit_side(account) { -v } else { v };
        let dc = if v > 0 {
            format!("{},", major(v))
        } else {
            format!(",{}", major(-v))
        };
        let cells = match written {
            Written::DebitsPositive => major(v),
            Written::OwnSense => major(own),
            Written::DebitCredit => dc,
            Written::OwnSenseAndDebitCredit => format!("{},{dc}", major(own)),
        };
        let _ = writeln!(out, ",{day},{kind},{num},{name},,{split},{cells},");
    }
    let _ = writeln!(
        out,
        "Total for {open}\n\n\"Accrual Basis Monday, November 30, 2026 09:12 AM GMT-08:00\""
    );
    out
}

fn typed(system: System, account: &str) -> Option<String> {
    TYPES
        .iter()
        .find(|(a, _)| system == System::QuickBooks && a.eq_ignore_ascii_case(account))
        .map(|(_, t)| (*t).to_owned())
}

fn read_typed(text: &str, date_format: Option<&str>) -> Result<Book, Error> {
    let given = Given {
        currency: "USD",
        currency_stated: true,
        date_format,
        kind: &typed,
        accounts: None,
    };
    read_given(text.as_bytes(), &given)
}

fn sorted_postings(b: &Book) -> Vec<(String, String, i64)> {
    let mut p = postings(b);
    p.sort();
    p
}

#[test]
fn a_lone_amount_column_is_read_by_the_sense_under_which_every_transaction_balances() {
    let plain = read_typed(&month(Written::DebitsPositive), None).unwrap();
    let own = read_typed(&month(Written::OwnSense), None).unwrap();
    let sided = read_typed(&month(Written::DebitCredit), None).unwrap();
    let both = read_typed(&month(Written::OwnSenseAndDebitCredit), None).unwrap();
    let reading = |b: &Book| b.amounts.as_ref().map(|a| a.reading);
    assert_eq!(
        [&plain, &own, &sided, &both].map(reading),
        [
            Some("debits_positive"),
            Some("account_sense"),
            Some("debit_and_credit_columns"),
            Some("debit_and_credit_columns"),
        ]
    );
    assert!(
        own.amounts
            .as_ref()
            .unwrap()
            .why
            .contains("4 of 6 transactions"),
        "{}",
        own.amounts.unwrap().why
    );
    assert_eq!(sorted_postings(&plain).len(), 12);
    for b in [&own, &sided, &both] {
        assert_eq!(sorted_postings(b), sorted_postings(&plain));
        assert_eq!(
            b.records(|a| a == "Harbor Checking"),
            plain.records(|a| a == "Harbor Checking")
        );
    }
    assert_eq!(plain.read_as, "QuickBooks Online");
}

#[test]
fn a_ledger_in_each_account_s_own_sense_without_types_is_refused_and_each_way_its_advice_offers_reads_it()
 {
    let own = month(Written::OwnSense);
    let why = read(own.as_bytes(), "USD").err().unwrap().to_string();
    assert!(
        why.contains("import the account list first") && why.contains("tick Debit and Credit"),
        "{why}"
    );
    assert!(read_typed(&own, None).is_ok());
    assert!(read(month(Written::OwnSenseAndDebitCredit).as_bytes(), "USD").is_ok());
}

#[test]
fn a_ledger_balanced_in_neither_sense_is_refused_by_transaction_and_its_debit_and_credit_columns_read()
 {
    let wrong = |system: System, account: &str| {
        if account == "Kiln Supplies" {
            Some("Equity".to_owned())
        } else {
            typed(system, account)
        }
    };
    let given = Given {
        currency: "USD",
        currency_stated: true,
        date_format: None,
        kind: &wrong,
        accounts: None,
    };
    let why = read_given(month(Written::OwnSense).as_bytes(), &given)
        .err()
        .unwrap()
        .to_string();
    assert!(
        why.contains("the Bill of 2026-11-03 number KS-9") && why.contains("balances neither"),
        "{why}"
    );
    assert!(read_given(month(Written::OwnSenseAndDebitCredit).as_bytes(), &given).is_ok());
}

#[test]
fn a_ledger_both_senses_balance_with_different_lines_is_refused_and_its_columns_read() {
    let text = format!(
        "{QB_LEDGER}Pottery Sales\n,11/02/2026,Transfer,,,,Owner Equity,50.00,\nOwner Equity\n\
         ,11/02/2026,Transfer,,,,Pottery Sales,-50.00,\n"
    );
    let kinds = |_: System, a: &str| {
        Some(
            if a == "Owner Equity" {
                "Equity"
            } else {
                "Income"
            }
            .to_owned(),
        )
    };
    let given = Given {
        currency: "USD",
        currency_stated: true,
        date_format: None,
        kind: &kinds,
        accounts: None,
    };
    let why = read_given(text.as_bytes(), &given)
        .err()
        .unwrap()
        .to_string();
    assert!(
        why.contains("both with debits positive and in each account's own sense"),
        "{why}"
    );
    let sided = text
        .replace("Split,Amount,Balance", "Split,Debit,Credit,Balance")
        .replace("50.00,\n", "50.00,,\n")
        .replace("-50.00,,", ",50.00,");
    assert!(read_given(sided.as_bytes(), &given).is_ok(), "{sided}");
}

#[test]
fn an_account_list_s_run_time_row_is_counted_never_an_account() {
    let list = "Ferncliff Pottery\nAccount List\n\nFull name,Type,Detail type,Description,Total balance\n\
        Harbor Checking,Bank,Checking,,77.60\nPottery Sales,Income,Sales of Product Income,,65.00\n\
        \"11/30/2026 9:12:44 AM GMT-08:00\",,,,\nNo Type Row,,,,\n";
    let b = read(list.as_bytes(), "USD").unwrap();
    assert_eq!(
        b.accounts
            .iter()
            .map(|a| a.name.as_str())
            .collect::<Vec<_>>(),
        ["Harbor Checking", "Pottery Sales"]
    );
    assert_eq!(b.footer_rows, 2);
    let typed_stamp =
        "Account,Type,Detail Type\nHarbor Checking,Bank,Checking\n\"Nov 30, 2026 09:12\",Bank,\n";
    assert_eq!(read(typed_stamp.as_bytes(), "USD").unwrap().footer_rows, 1);
    let tb = "Ferncliff Pottery\nTrial Balance\n\"As of November 30, 2026\"\n\n,Debit,Credit\n\
        Harbor Checking,65.00,\nPottery Sales,,65.00\n\"30 November 2026 9:12 AM\",,\n";
    let b = read(tb.as_bytes(), "USD").unwrap();
    assert_eq!((b.accounts.len(), b.footer_rows), (2, 1));
}

#[test]
fn a_quickbooks_desktop_ledger_and_account_list_read_as_desktop() {
    let list = ",Account,Type,Balance Total,Description,Accnt. #,Tax Line\n,Harbor Checking,Bank,77.60,,,\n\
        ,Pottery Sales,Income,65.00,,,\n,Pottery Sales:Mugs,Income,0.00,,,\n";
    let b = read(list.as_bytes(), "USD").unwrap();
    assert_eq!(
        (b.read_as, b.report, b.accounts.len()),
        ("QuickBooks Desktop", Report::AccountList, 3)
    );
    let ledger = ",,,Type,Date,Num,Adj,Name,Memo,Split,Debit,Credit,Balance\n\
        ,Harbor Checking,,,,,,,,,,,\n\
        ,,,Sales Receipt,11/02/2026,1201,,Wren Ashby,,Pottery Sales:Mugs,80.00,,80.00\n\
        ,Total Harbor Checking,,,,,,,,,,,80.00\n\
        ,Pottery Sales,,,,,,,,,,,\n\
        ,,Mugs,,,,,,,,,,\n\
        ,,,Sales Receipt,11/02/2026,1201,,Wren Ashby,,Harbor Checking,,80.00,-80.00\n\
        ,,Total Mugs,,,,,,,,,,-80.00\n\
        ,Total Pottery Sales,,,,,,,,,,,-80.00\n\
        TOTAL,,,,,,,,,,,,0.00\n";
    let b = read(ledger.as_bytes(), "USD").unwrap();
    assert_eq!(
        (b.read_as, b.system, b.report),
        (
            "QuickBooks Desktop",
            System::QuickBooks,
            Report::GeneralLedger
        )
    );
    assert_eq!(
        sorted_postings(&b),
        [
            (
                "sales-receipt-1201-2026-11-02".to_owned(),
                "Harbor Checking".to_owned(),
                8000
            ),
            (
                "sales-receipt-1201-2026-11-02".to_owned(),
                "Pottery Sales:Mugs".to_owned(),
                -8000
            ),
        ]
    );
    assert_eq!(
        b.records(|a| a == "Harbor Checking")[0]["amount_minor"],
        8000
    );
}

fn xero_ledger(days: [&str; 2]) -> String {
    format!(
        "General Ledger Detail\nFerncliff Pottery\nFor the period 1 November 2026 to 30 November 2026\n\n\
         Date,Source,Description,Reference,Debit,Credit,Running Balance\nHarbor Account (090),,,,,,\n\
         Opening Balance,,,,,,0.00\n{0},Receive Money,Wren Ashby,R-1,80.00,,\n{1},Spend Money,Brookfield Clay,S-2,,12.00,\n\
         Total Harbor Account (090),,,,,,\nClosing Balance,,,,,,\nSales (200),,,,,,\n\
         {0},Receive Money,Wren Ashby,R-1,,80.00,\nTotal Sales (200),,,,,,\nSupplies (310),,,,,,\n\
         {1},Spend Money,Brookfield Clay,S-2,12.00,,\nTotal Supplies (310),,,,,,\n",
        days[0], days[1]
    )
}

#[test]
fn dates_as_a_spreadsheet_saves_them_read_by_the_one_form_that_fits_and_ask_when_two_fit() {
    let text = read(xero_ledger(["2 Nov 2026", "11 Nov 2026"]).as_bytes(), "USD").unwrap();
    let days = |b: &Book| {
        b.records(|_| false)
            .iter()
            .map(|r| r["occurred_at"].clone())
            .collect::<Vec<_>>()
    };
    let us = xero_ledger(["11/2/2026", "11/11/2026"]);
    let why = read(us.as_bytes(), "USD").err().unwrap().to_string();
    assert!(
        why.contains("--date-format %m/%d/%Y and --date-format %d/%m/%Y"),
        "{why}"
    );
    let us_read = read_typed(&us, Some("%m/%d/%Y")).unwrap();
    assert_eq!(
        (days(&us_read), us_read.date_format.as_str()),
        (days(&text), "%m/%d/%Y")
    );
    // A day past the 12th shows which comes first.
    let uk = read(xero_ledger(["02/11/2026", "13/11/2026"]).as_bytes(), "USD").unwrap();
    assert_eq!(
        (days(&uk)[0].clone(), uk.date_format.as_str()),
        (json!("2026-11-02"), "%d/%m/%Y")
    );
    let iso = read(xero_ledger(["2026-11-02", "2026-11-11"]).as_bytes(), "USD").unwrap();
    assert_eq!(days(&iso), days(&text));
    let wrong = read_typed(&us, Some("%d %b %Y")).err().unwrap().to_string();
    assert!(wrong.contains("--date-format %m/%d/%Y reads"), "{wrong}");
    let bad = read_typed(&us, Some("%Y")).err().unwrap().to_string();
    assert!(bad.contains("a day, a month and a year"), "{bad}");
}

#[test]
fn every_books_refusal_s_advice_reads_the_file_when_followed() {
    // A date no single form reads names the form that reads its cell.
    let mixed = xero_ledger(["2 Nov 2026", "11/13/2026"]);
    let why = read(mixed.as_bytes(), "USD").err().unwrap().to_string();
    assert!(why.contains("--date-format %m/%d/%Y reads"), "{why}");
    assert!(read(xero_ledger(["11/2/2026", "11/13/2026"]).as_bytes(), "USD").is_ok());
    // No amount column: add one.
    let bare = QB_LEDGER.replace(",Amount,Balance", ",Balance");
    let why = read(
        format!("{bare}Harbor Checking\n,11/02/2026,Deposit,,,,Pottery Sales,,\n").as_bytes(),
        "USD",
    )
    .err()
    .unwrap()
    .to_string();
    assert!(why.contains("add the Amount column"), "{why}");
    assert!(read(format!("{QB_LEDGER}Harbor Checking\n,11/02/2026,Deposit,,,,Pottery Sales,5.00,\nPottery Sales\n\
        ,11/02/2026,Deposit,,,,Harbor Checking,-5.00,\n").as_bytes(), "USD").is_ok());
    // No header: the advice names the columns a ledger needs.
    let why = read(b"Date,Memo,Amount\n11/02/2026,x,1.00\n", "USD")
        .err()
        .unwrap()
        .to_string();
    assert!(why.contains("Date, Transaction Type"), "{why}");
    // An empty ledger with no period in its title: export it with the period shown.
    let quiet = format!("{QB_LEDGER}TOTAL,,,,,,,0.00,\n");
    assert!(
        read(quiet.as_bytes(), "USD")
            .err()
            .unwrap()
            .to_string()
            .contains("report period shown")
    );
    assert!(
        read(
            quiet
                .replace("General Ledger\n", "General Ledger\nNovember 2026\n")
                .as_bytes(),
            "USD"
        )
        .is_ok()
    );
}

// The two real receivables aging summaries: QuickBooks Online's sample company and Xero's US demo company.
const QB_AGING: &str = "quickbooks-ar-aging-summary.csv";
const XERO_AGING: &str = "xero-ar-aging-summary.xlsx";

// A fixture as the text the reader sees: a workbook as the CSV it saves as.
fn aging_text(name: &str) -> String {
    let bytes = sample(name);
    match crate::xlsx::to_csv(&bytes).unwrap() {
        Some(csv) => String::from_utf8(csv).unwrap(),
        None => String::from_utf8(bytes).unwrap(),
    }
}

fn aging(text: &str) -> Book {
    read(text.as_bytes(), "USD").unwrap()
}

// The real file with one piece changed; the piece must be there, so a planted fault is never a no-op.
fn planted(name: &str, from: &str, to: &str) -> String {
    let text = aging_text(name);
    assert_eq!(text.matches(from).count(), 1, "{name}: {from:?}");
    text.replacen(from, to, 1)
}

fn labels(b: &Book) -> Vec<&str> {
    b.aging[0].buckets.iter().map(|(l, _)| l.as_str()).collect()
}

#[test]
fn a_real_aging_summary_reads_its_customer_rows() {
    let qb = aging(&aging_text(QB_AGING));
    assert_eq!(
        (qb.system, qb.report),
        (System::QuickBooks, Report::ArAgingSummary)
    );
    assert_eq!(qb.as_of, Some(date!(2026 - 12 - 06)));
    assert_eq!(qb.aging.len(), 17);
    assert_eq!(
        labels(&qb),
        ["CURRENT", "1 - 30", "31 - 60", "61 - 90", "91 AND OVER"]
    );
    let total: i64 = qb.aging.iter().map(|a| a.total_minor).sum();
    assert_eq!(total, 654_278);
    // The run time under the total is the one row after it.
    assert_eq!(qb.footer_rows, 1);
    let red_rock = qb.aging.iter().find(|a| a.line == 18).unwrap();
    assert_eq!(red_rock.customer, "Juniper Diner");
    assert_eq!(
        red_rock.buckets.iter().map(|(_, v)| *v).collect::<Vec<_>>(),
        [5_500, 0, 0, 13_200, 0]
    );
    assert_eq!(red_rock.total_minor, 18_700);

    let xero = aging(&aging_text(XERO_AGING));
    assert_eq!(
        (xero.system, xero.report),
        (System::Xero, Report::ArAgingSummary)
    );
    assert_eq!(xero.as_of, Some(date!(2026 - 12 - 31)));
    assert_eq!(
        xero.aging.iter().map(|a| a.line).collect::<Vec<_>>(),
        [7, 8, 9, 10, 11, 12]
    );
    assert_eq!(
        labels(&xero),
        ["1 - 30 Days", "31 - 60 Days", "61 - 90 Days", "Older"]
    );
    let total: i64 = xero.aging.iter().map(|a| a.total_minor).sum();
    assert_eq!(total, 788_980);
    let city = &xero.aging[2];
    assert_eq!(
        (city.customer.as_str(), city.total_minor),
        ("Teal Limousines", 103_450)
    );
    assert_eq!(
        city.buckets.iter().map(|(_, v)| *v).collect::<Vec<_>>(),
        [0, 58_000, 2_450, 43_000]
    );
    // The Percentage of total row is the one row after the total.
    assert_eq!(xero.footer_rows, 1);
    for b in [&qb, &xero] {
        assert!(b.accounts.is_empty() && b.postings.is_empty());
    }
}

// Rule 1: only customer rows are records, and every total row must equal the sum of the rows under it.
#[test]
fn an_aging_summary_keeps_customer_rows_only_and_checks_every_total() {
    let qb = aging(&aging_text(QB_AGING));
    let lines: Vec<usize> = qb.aging.iter().map(|a| a.line).collect();
    // Line 8 and 20 are parents, 11 and 22 their totals, 27 the report's total.
    for not_a_customer in [8, 11, 20, 22, 27, 31] {
        assert!(!lines.contains(&not_a_customer), "{not_a_customer}");
    }
    assert!(qb.aging.iter().all(|a| !a.customer.starts_with("Total")));
    let subs: Vec<(&str, Option<&str>)> = qb
        .aging
        .iter()
        .filter(|a| a.parent.is_some())
        .map(|a| (a.customer.as_str(), a.parent.as_deref()))
        .collect();
    assert_eq!(
        subs,
        [
            ("12 Harbor Street", Some("Cedar Sports")),
            ("40 Mill Lane", Some("Cedar Sports")),
            ("Moss Design", Some("Lena Moss")),
        ]
    );
    let xero = aging(&aging_text(XERO_AGING));
    assert!(!xero.aging.iter().any(|a| a.line == 13 || a.line == 15));

    // A parent's total one cent off, the report's total one cent off, and a customer row gone.
    refused(
        &planted(
            QB_AGING,
            "Total for Cedar Sports,\"1,250.00\"",
            "Total for Cedar Sports,\"1,250.01\"",
        ),
        "line 11: the Total for Cedar Sports row says CURRENT is 1,250.01, but the customer rows under it \
         add up to 1,250.00",
    );
    refused(
        &planted(QB_AGING, "\"$6,542.78\"", "\"$6,542.79\""),
        "line 27: the report's total row says Total is 6,542.79, but the customer rows under it add up to 6,542.78",
    );
    refused(
        &planted(QB_AGING, "Hana Ruiz,288.16,,,,,288.16\r\n", ""),
        "the report's total row says CURRENT is 4,748.63, but the customer rows under it add up to 4,460.47",
    );
    refused(
        &planted(QB_AGING, "Total for Lena Moss", "Total for Lena Mos"),
        "line 22: the row Total for Lena Mos closes no parent customer",
    );
    // Xero writes its totals as SUM formulas: one that leaves a customer out is refused, and a stated total is checked.
    refused(
        &planted(XERO_AGING, "=SUM(F7:F12)", "=SUM(F7:F11)"),
        "line 13: the report's total row holds the formula =SUM(F7:F11) in its Total column",
    );
    // A SUM is accepted only over exactly the customer rows: one row past the last customer, or one that skips the
    // first, is refused.
    refused(
        &planted(XERO_AGING, "=SUM(B7:B12)", "=SUM(B7:B13)"),
        "line 13: the report's total row holds the formula =SUM(B7:B13) in its 1 - 30 Days column",
    );
    refused(
        &planted(XERO_AGING, "=SUM(B7:B12)", "=SUM(B8:B12)"),
        "line 13: the report's total row holds the formula =SUM(B8:B12) in its 1 - 30 Days column",
    );
    refused(
        &planted(XERO_AGING, "=SUM(C7:C12)", "7247.09"),
        "line 13: the report's total row says 31 - 60 Days is 7,247.09, but the customer rows under it add up to \
         7,247.10",
    );
    let stated = aging(&planted(XERO_AGING, "=SUM(C7:C12)", "7247.10"));
    assert_eq!(stated.aging.len(), 6);
    // With its total row gone the report may be cut short, so it is refused.
    refused(
        &planted(QB_AGING, "TOTAL,", "Quill Consulting II,"),
        "no total row (TOTAL or Total) ends the report",
    );
}

// Rule 2: blank rows, the title, the run time and Xero's Percentage of total row hold no money; any other row is refused.
#[test]
fn an_aging_summary_refuses_a_row_it_does_not_know() {
    refused(
        &planted(XERO_AGING, "Percentage of total,", "Share of total,"),
        "line 15: the row Share of total comes after the report's total on line 13",
    );
    refused(
        &planted(
            QB_AGING,
            "Hana Ruiz,",
            "Collections memo,,,,,,\r\nHana Ruiz,",
        ),
        "line 16: the row Collections memo holds no amounts and no Total for Collections memo row closes it",
    );
    refused(
        &planted(
            QB_AGING,
            "\r\n\r\n\r\n\"",
            "\r\nWrite-offs,1.00,,,,,1.00\r\n\r\n\"",
        ),
        "line 29: the row Write-offs comes after the report's total on line 27",
    );
    refused(
        &planted(XERO_AGING, "Total,=SUM", "Totals due,=SUM"),
        "line 13: the 1 - 30 Days cell of Totals due is a formula Excel has not calculated",
    );
    refused(
        &planted(QB_AGING, "TOTAL,", ","),
        "line 27: the row holds amounts but names no customer",
    );
}

// Rule 3: each customer row's age columns add up to its Total, and the labels come from the header.
#[test]
fn an_aging_summary_row_must_add_up_and_carries_its_header_labels() {
    refused(
        &planted(
            QB_AGING,
            "Hana Ruiz,288.16,,,,,288.16",
            "Hana Ruiz,288.16,,,,,288.17",
        ),
        "line 16: the age columns of Hana Ruiz add up to 288.16, not to its Total of 288.17",
    );
    refused(
        &planted(
            XERO_AGING,
            "Sage Club,0,410,0,0,410",
            "Sage Club,0,410,0,0,411",
        ),
        "line 8: the age columns of Sage Club add up to 410.00, not to its Total of 411.00",
    );
    let relabeled = aging(&planted(QB_AGING, "91 AND OVER", "Over 90 days"));
    assert_eq!(labels(&relabeled)[4], "Over 90 days");
    let relabeled = aging(&planted(XERO_AGING, "Older", "91+ Days"));
    assert_eq!(labels(&relabeled)[3], "91+ Days");
    refused(
        &planted(QB_AGING, ",CURRENT,1 - 30,", ",CURRENT,,"),
        "column 3 of the header has no label",
    );
}

// Rule 4: a credit stays negative in its column and in the Total.
#[test]
fn an_aging_summary_keeps_a_credit_negative() {
    let qb = aging(
        &planted(
            QB_AGING,
            "Ginger Bakery,,,64.00,,,64.00",
            "Ginger Bakery,(20.00),,64.00,,,44.00",
        )
        .replace("\"4,748.63\"", "\"4,728.63\"")
        .replace("\"$6,542.78\"", "\"$6,522.78\""),
    );
    let kookies = qb.aging.iter().find(|a| a.line == 15).unwrap();
    assert_eq!(kookies.buckets[0].1, -2_000);
    assert_eq!(kookies.total_minor, 4_400);
    let xero = aging(&planted(
        XERO_AGING,
        "Sage Club,0,410,0,0,410",
        "Sage Club,-34,410,0,0,376",
    ));
    assert_eq!(xero.aging[1].buckets[0].1, -3_400);
    assert_eq!(xero.aging[1].total_minor, 37_600);
    let all_credit = aging(&planted(
        XERO_AGING,
        "Sage Club,0,410,0,0,410",
        "Sage Club,0,-410,0,0,-410",
    ));
    assert_eq!(all_credit.aging[1].total_minor, -41_000);
}

// Rule 5: the day comes from the file's title, never from today.
#[test]
fn an_aging_summary_with_no_day_in_its_title_is_refused() {
    let why = "the report does not say the day it stands at";
    refused(
        &planted(QB_AGING, "\"As of Dec 6, 2026\",,,,,,\r\n", ""),
        why,
    );
    refused(
        &planted(XERO_AGING, "\"As of December 31, 2026\",,,,,\n", ""),
        why,
    );
    refused(
        &planted(QB_AGING, "As of Dec 6, 2026", "As of Dec 32, 2026"),
        "does not give a day Quarter can read",
    );
}

// The payables agings, invented in QuickBooks' and Xero's layouts: a vendor row each, a vendor's credit (a debit
// balance) negative on its own row, and Xero's Aged Payables section with its own total row and a Total row naming it.
const QB_AP: &str = "quickbooks-ap-aging-summary.csv";
const XERO_AP: &str = "xero-ap-aging-summary.xlsx";

#[test]
fn a_payables_aging_reads_one_line_per_vendor_and_keeps_a_credit_negative() {
    let qb = aging(&aging_text(QB_AP));
    assert_eq!(
        (qb.system, qb.report),
        (System::QuickBooks, Report::ApAgingSummary)
    );
    assert_eq!(qb.as_of, Some(date!(2026 - 12 - 06)));
    assert_eq!(qb.aging.len(), 6);
    assert_eq!(qb.aging.iter().map(|a| a.total_minor).sum::<i64>(), 160_475);
    let glen = qb
        .aging
        .iter()
        .find(|a| a.customer == "Glen Paper Co.")
        .unwrap();
    assert_eq!(
        (glen.total_minor, glen.buckets[0].1, glen.line),
        (-2_500, -2_500, 11)
    );
    assert_eq!(qb.footer_rows, 1);

    let xero = aging(&aging_text(XERO_AP));
    assert_eq!(
        (xero.system, xero.report),
        (System::Xero, Report::ApAgingSummary)
    );
    assert_eq!(xero.as_of, Some(date!(2026 - 12 - 31)));
    assert_eq!(
        xero.aging.iter().map(|a| a.line).collect::<Vec<_>>(),
        (9..=15).collect::<Vec<_>>()
    );
    // Aged Payables is a section of the report, not a parent vendor.
    assert!(xero.aging.iter().all(|a| a.parent.is_none()));
    assert_eq!(
        xero.aging.iter().map(|a| a.total_minor).sum::<i64>(),
        367_705
    );
    assert_eq!(xero.aging[6].total_minor, -4_000);
    assert_eq!(xero.footer_rows, 1);
    // The receivables agings are still receivables.
    assert_eq!(
        aging(&aging_text(XERO_AGING)).report,
        Report::ArAgingSummary
    );
}

#[test]
fn a_payables_aging_checks_every_total_row() {
    refused(
        &planted(QB_AP, "\"$1,604.75\"", "\"$1,604.76\""),
        "line 12: the report's total row says Total is 1,604.76, but the vendor rows under it add up to 1,604.75",
    );
    refused(
        &planted(XERO_AP, "=SUM(C9:C15)", "=SUM(C9:C14)"),
        "line 16: the Total Aged Payables row holds the formula =SUM(C9:C14) in its 31 - 60 Days column",
    );
    // The report's Total names the section's total row: any other row is refused.
    refused(
        &planted(XERO_AP, "=F16", "=F15"),
        "line 18: the report's total row holds the formula =F15 in its Total column",
    );
    refused(
        &planted(XERO_AP, "Total Aged Payables,", "Total Aged Payable,"),
        "line 16: the 1 - 30 Days cell of Total Aged Payable is a formula Excel has not calculated",
    );
}

// The vendors' own demo-company exports are not in this repository (their terms for redistribution are not checked).
// Set QUARTER_REAL_EXPORTS to a folder holding them to read them here; without it this test says so and passes.
#[test]
fn the_real_demo_company_agings_read_when_given() {
    let Ok(dir) = std::env::var("QUARTER_REAL_EXPORTS") else {
        eprintln!("skipped: set QUARTER_REAL_EXPORTS to the folder of real demo-company exports");
        return;
    };
    let read_one = |name: &str| {
        let bytes = std::fs::read(format!("{dir}/{name}")).unwrap();
        let text = match crate::xlsx::to_csv(&bytes).unwrap() {
            Some(csv) => String::from_utf8(csv).unwrap(),
            None => String::from_utf8(bytes).unwrap(),
        };
        aging(&text)
    };
    let qb_ap = read_one("quickbooks-sample-ap-aging-summary-2026-12-06.csv");
    assert_eq!(qb_ap.report, Report::ApAgingSummary);
    assert_eq!(qb_ap.aging.len(), 5);
    assert_eq!(
        qb_ap.aging.iter().map(|a| a.total_minor).sum::<i64>(),
        160_267
    );
    let xero_ap = read_one("xero-demo-us-ap-aging-summary-2026-12-31.xlsx");
    assert_eq!(xero_ap.report, Report::ApAgingSummary);
    assert_eq!(xero_ap.aging.len(), 13);
    assert_eq!(
        xero_ap.aging.iter().map(|a| a.total_minor).sum::<i64>(),
        1_029_184
    );
    let qb = read_one("quickbooks-sample-ar-aging-summary-2026-12-06.csv");
    assert_eq!(qb.aging.len(), 17);
    assert_eq!(qb.aging.iter().map(|a| a.total_minor).sum::<i64>(), 528_152);
    let xero = read_one("xero-demo-us-ar-aging-summary-2026-12-31.xlsx");
    assert_eq!(xero.aging.len(), 6);
    assert_eq!(
        xero.aging.iter().map(|a| a.total_minor).sum::<i64>(),
        917_263
    );
}

// A Xero US trial balance: year-to-date debit and credit columns, the day As of in its title, a comparison column for a
// past day that is never read, and a Total row of SUM formulas Xero saves as 0. Every name and amount is invented.
const XERO_US_TB: &str = "xero-us-trial-balance.xlsx";

#[test]
fn a_xero_us_trial_balance_reads_its_year_to_date_columns_only() {
    let b = aging(&aging_text(XERO_US_TB));
    assert_eq!((b.system, b.report), (System::Xero, Report::TrialBalance));
    assert_eq!(b.as_of, Some(date!(2026 - 12 - 31)));
    assert_eq!(b.accounts.len(), 12);
    let balance = |name: &str| {
        b.accounts
            .iter()
            .find(|a| a.name == name)
            .and_then(|a| a.balance_minor)
            .unwrap()
    };
    // A bank account at a credit balance stays a credit; Wages is its year-to-date debit, not the comparison column.
    assert_eq!(balance("Operating Account"), -12_040);
    assert_eq!(balance("Wages"), 638_000);
    assert_eq!(b.accounts[0].line, 6);
    let debits: i64 = b
        .accounts
        .iter()
        .filter_map(|a| a.balance_minor)
        .filter(|m| *m > 0)
        .sum();
    assert_eq!(debits, 2_365_595);
    // The comparison column is never read: changing it changes nothing.
    let other = aging(&planted(XERO_US_TB, "-1172.05", "99999"));
    assert_eq!(
        other
            .accounts
            .iter()
            .map(|a| a.balance_minor)
            .collect::<Vec<_>>(),
        b.accounts
            .iter()
            .map(|a| a.balance_minor)
            .collect::<Vec<_>>()
    );
}

#[test]
fn a_trial_balance_total_row_must_equal_its_account_rows() {
    refused(
        &planted(XERO_US_TB, "=SUM(D6:D17)", "=SUM(D7:D17)"),
        "line 18: the total row's debit is the formula =SUM(D7:D17), which does not add exactly the account rows \
         (lines 6 to 17)",
    );
    refused(
        &planted(XERO_US_TB, "=SUM(E6:E17)", "23655.94"),
        "line 18: the total row says the credits are 23,655.94, but the account rows add up to 23,655.95",
    );
    let stated = aging(&planted(XERO_US_TB, "=SUM(E6:E17)", "23655.95"));
    assert_eq!(stated.accounts.len(), 12);
    // A QuickBooks TOTAL row is checked the same way.
    let tb = String::from_utf8(sample("quickbooks-trial-balance.csv")).unwrap();
    assert_eq!(
        tb.matches("TOTAL,\"$283,300.00\",\"$283,300.00\"").count(),
        1
    );
    refused(
        &tb.replace(
            "TOTAL,\"$283,300.00\",\"$283,300.00\"",
            "TOTAL,\"$283,300.01\",\"$283,300.00\"",
        ),
        "the total row says the debits are 283,300.01, but the account rows add up to 283,300.00",
    );
}

// The vendor's own export, read only when QUARTER_REAL_EXPORTS names the folder holding it; never in this repository.
#[test]
fn the_real_xero_us_trial_balance_reads_when_given() {
    let Ok(dir) = std::env::var("QUARTER_REAL_EXPORTS") else {
        eprintln!("skipped: set QUARTER_REAL_EXPORTS to the folder of real demo-company exports");
        return;
    };
    let bytes = std::fs::read(format!("{dir}/xero-demo-us-trial-balance-2026-12-31.xlsx")).unwrap();
    let text = String::from_utf8(crate::xlsx::to_csv(&bytes).unwrap().unwrap()).unwrap();
    let b = aging(&text);
    assert_eq!((b.system, b.report), (System::Xero, Report::TrialBalance));
    assert_eq!(b.as_of, Some(date!(2026 - 12 - 31)));
    assert_eq!(b.accounts.len(), 28);
    let debits: i64 = b
        .accounts
        .iter()
        .filter_map(|a| a.balance_minor)
        .filter(|m| *m > 0)
        .sum();
    assert_eq!(debits, 5_553_210);
}

// Xero's Account Transactions report, invented in its layout: each account's lines, opening and closing balances,
// Total rows of SUM formulas, Excel day numbers for dates, and planted pairs, a decoy and an ambiguous payment.
const XERO_AT: &str = "xero-account-transactions.xlsx";

fn basis(b: &Book, line: usize) -> (&str, Option<&str>) {
    let p = b.postings.iter().find(|p| p.line == line).unwrap();
    (p.entry.as_str(), p.basis)
}

#[test]
fn a_xero_account_transactions_report_reads_its_lines_and_opening_balances() {
    let b = aging(&aging_text(XERO_AT));
    assert_eq!(
        (b.system, b.report),
        (System::Xero, Report::AccountTransactions)
    );
    assert_eq!(b.postings.len(), 12);
    let rent = b.postings.iter().find(|p| p.line == 38).unwrap();
    assert_eq!(
        (
            rent.day,
            rent.account.as_str(),
            rent.amount_minor,
            rent.party.as_deref(),
            rent.kind.as_deref()
        ),
        (
            date!(2026 - 10 - 06),
            "Rent",
            120_000,
            Some("Harbor Lane Properties"),
            None
        )
    );
    // Opening balances are never ledger lines: they stand at the day before the period.
    assert_eq!(b.opening_as_of, Some(date!(2026 - 09 - 30)));
    let openings: Vec<(&str, i64, usize)> = b
        .openings
        .iter()
        .map(|o| (o.account.as_str(), o.balance_minor, o.line))
        .collect();
    assert_eq!(
        openings,
        [
            ("Operating Account", 500_000, 8),
            ("Trade Debtors", 80_000, 18),
            ("Historical Adjustment", -90_000, 27)
        ]
    );
    assert_eq!(b.span, Some((date!(2026 - 10 - 06), date!(2026 - 10 - 15))));
    assert_eq!(
        b.notes,
        [
            "entries are paired from Related account, not from a transaction id: 8 rows paired, 4 single",
            "1 row(s) say there were no transactions within the period"
        ]
    );
}

#[test]
fn account_transactions_pair_rows_only_when_each_names_the_other() {
    let b = aging(&aging_text(XERO_AT));
    // The rent payment and the rent expense name each other's account: one entry.
    assert_eq!(basis(&b, 9), ("pair-9-38", Some("paired")));
    assert_eq!(basis(&b, 38), ("pair-9-38", Some("paired")));
    assert_eq!(basis(&b, 13), ("pair-13-21", Some("paired")));
    assert_eq!(basis(&b, 22), ("pair-22-34", Some("paired")));
    // Birch Studio's cash sale pairs with the sale; the decoy in Trade Debtors has the same day, contact, reference
    // and amount, but names the bank while the bank's row names the sale, so it stays single.
    assert_eq!(basis(&b, 12), ("pair-12-33", Some("paired")));
    assert_eq!(basis(&b, 20), ("row-20", Some("single")));
    // Two identical payments could each pair with one receipt: none pairs.
    for line in [10, 11, 19] {
        assert_eq!(
            basis(&b, line),
            (format!("row-{line}").as_str(), Some("single"))
        );
    }
}

// Xero writes each date as a day number in a date format, read by the workbook's own date system: the same report from
// a 1904 workbook reads the same days. A bare day number with no date format is refused, since once the workbook is
// read as CSV its date system is gone and the same number is a day four years apart in the two.
#[test]
fn account_transactions_read_dates_by_the_workbooks_own_date_system() {
    let days = |name: &str| -> Vec<(usize, time::Date)> {
        aging(&aging_text(name))
            .postings
            .iter()
            .map(|p| (p.line, p.day))
            .collect()
    };
    let plain = days(XERO_AT);
    assert_eq!(plain, days("xero-account-transactions-1904.xlsx"));
    assert_eq!(plain[0], (9, date!(2026 - 10 - 06)));
    refused(
        &planted(
            XERO_AT,
            "2026-10-06,Harbor Lane Properties,Payment",
            "46301,Harbor Lane Properties,Payment",
        ),
        "line 9: the row under 091 - Operating Account is not a line, a total or a balance Quarter knows: its Date is \
         not a date (a bare day number with no date format is refused, since its date system is not known)",
    );
}

#[test]
fn account_transactions_check_every_total_and_closing_balance() {
    refused(
        &planted(XERO_AT, "0,5050,0", "0,5051,0"),
        "line 15: the Closing Balance of 091 - Operating Account is 5,051.00, but its opening and its lines come to \
         5,050.00",
    );
    refused(
        &planted(XERO_AT, "=SUM(F9:F13)", "=SUM(F9:F12)"),
        "line 14: the Total row of 091 - Operating Account says its debits are =SUM(F9:F12), which is not what its \
         lines add up to (1,250.00)",
    );
    refused(
        &planted(
            XERO_AT,
            "=SUM(G14,G23,G29,G35,G39)",
            "=SUM(G14,G23,G29,G35)",
        ),
        "line 41: the report's Total says its credits are =SUM(G14,G23,G29,G35), which is not every account's Total \
         row",
    );
    refused(
        &planted(
            XERO_AT,
            "2026-10-10,Cedar Florist,Payment: Cedar Florist,INV-0103,200",
            "Oct 10,Cedar Florist,Payment: Cedar Florist,INV-0103,200",
        ),
        "line 13: the row under 091 - Operating Account is not a line, a total or a balance Quarter knows: its Date \
         is not a date",
    );
}

// The vendor's own export, read only when QUARTER_REAL_EXPORTS names the folder holding it; never in this repository.
#[test]
fn the_real_xero_account_transactions_read_when_given() {
    let Ok(dir) = std::env::var("QUARTER_REAL_EXPORTS") else {
        eprintln!("skipped: set QUARTER_REAL_EXPORTS to the folder of real demo-company exports");
        return;
    };
    let bytes = std::fs::read(format!(
        "{dir}/xero-demo-us-account-transactions-2026-10-01-to-2026-12-31.xlsx"
    ))
    .unwrap();
    let b = aging(&String::from_utf8(crate::xlsx::to_csv(&bytes).unwrap().unwrap()).unwrap());
    assert_eq!(b.report, Report::AccountTransactions);
    assert_eq!(b.postings.len(), 304);
    assert_eq!(b.postings.iter().map(|p| p.amount_minor).sum::<i64>(), 0);
    let accounts: BTreeSet<&str> = b.postings.iter().map(|p| p.account.as_str()).collect();
    assert_eq!(accounts.len(), 29);
    assert_eq!(b.openings.len(), 12);
    assert_eq!(b.opening_as_of, Some(date!(2026 - 09 - 30)));
    let paired = b
        .postings
        .iter()
        .filter(|p| p.basis == Some("paired"))
        .count();
    assert_eq!((paired, b.postings.len() - paired), (168, 136));
}

// QuickBooks Online's current general ledger, with a Distribution account column and each amount in its account's own
// sense, read with its Account List. Both invented, in the real layouts.
const QB_GL_NOW: &str = "quickbooks-general-ledger-distribution.csv";
const QB_ACCOUNT_LIST: &str = "quickbooks-account-list-types.csv";

fn list() -> super::AccountTypes {
    super::AccountTypes::read(&sample(QB_ACCOUNT_LIST), "USD").unwrap()
}

fn with_list(text: &str) -> Result<Book, Error> {
    super::read_with_accounts(text.as_bytes(), "USD", &list())
}

#[test]
fn the_quickbooks_account_list_reads_its_types_and_checks_its_total() {
    let b = book(QB_ACCOUNT_LIST);
    assert_eq!(
        (b.system, b.report),
        (System::QuickBooks, Report::AccountList)
    );
    assert_eq!(b.accounts.len(), 10);
    assert_eq!(b.accounts[6].name, "Garden Services:Plants and Soil");
    let types = list();
    assert_eq!(
        types.side("Accounts Payable (A/P)").as_deref(),
        Some("credit")
    );
    assert_eq!(
        types.side("Supplies:Plants and Soil").as_deref(),
        Some("debit")
    );
    assert_eq!(
        types.side("Garden Services:Plants and Soil").as_deref(),
        Some("credit")
    );
    refused(
        &planted(QB_ACCOUNT_LIST, "\"$10,754.60\"", "\"$10,754.61\""),
        "line 15: the Account List's TOTAL says 10,754.61, but its accounts' Total balances add up to 10,754.60",
    );
    let odd = planted(
        QB_ACCOUNT_LIST,
        "Utilities,Expenses,",
        "Utilities,Mystery Type,",
    );
    let Err(e) = super::AccountTypes::read(odd.as_bytes(), "USD") else {
        panic!("an unknown type was read");
    };
    assert!(
        e.to_string().contains(
            "line 14: the Account List gives Utilities the type Mystery Type, which is not in Quarter's table"
        ),
        "{e}"
    );
    let Err(e) = super::AccountTypes::read(&sample("quickbooks-trial-balance.csv"), "USD") else {
        panic!("a trial balance was taken as an account list");
    };
    assert!(
        e.to_string()
            .contains("--accounts takes the QuickBooks Online Account List"),
        "{e}"
    );
}

#[test]
fn a_quickbooks_ledger_in_account_sense_is_refused_without_its_account_list() {
    refused(
        &aging_text(QB_GL_NOW),
        "import the account list first: in QuickBooks Online open Reports, run Account List, export it as CSV, and \
         give it with --accounts FILE",
    );
}

#[test]
fn a_quickbooks_ledger_reads_each_account_by_its_full_path_and_side() {
    let b = with_list(&aging_text(QB_GL_NOW)).unwrap();
    assert_eq!(
        (b.system, b.report),
        (System::QuickBooks, Report::GeneralLedger)
    );
    let net: BTreeMap<&str, i64> = b.postings.iter().fold(BTreeMap::new(), |mut m, p| {
        *m.entry(p.account.as_str()).or_default() += p.amount_minor;
        m
    });
    // Debits positive, whatever the account's own sense: a bill credits Accounts Payable, and the two Plants and Soil
    // accounts under different parents stay apart.
    assert_eq!(
        net,
        BTreeMap::from([
            ("Accounts Payable (A/P)", -6_000),
            ("Accounts Receivable (A/R)", 30_000),
            ("Checking", 524_460),
            ("Garden Services", -45_000),
            ("Garden Services:Plants and Soil", -30_000),
            ("Inventory Asset", 7_500),
            ("Opening Balance Equity", -507_500),
            ("Supplies:Plants and Soil", 12_000),
            ("Utilities", 14_540),
        ])
    );
    assert_eq!(net.values().sum::<i64>(), 0);
    assert_eq!(
        b.notes,
        [
            "2 Inventory Adjust row(s) have no Amount (inventory quantity, no money): not read as lines",
            "1 line(s) have an empty Split: each is grouped into its transaction by date, type, number and name"
        ]
    );
    // The empty-Split bill is one entry of two lines; the blank Inventory Adjust rows are no line.
    let bill: Vec<i64> = b
        .postings
        .iter()
        .filter(|p| p.day == date!(2026 - 09 - 15))
        .map(|p| p.amount_minor)
        .collect();
    assert_eq!(bill, [-6_000, 6_000]);
    assert!(b.postings.iter().all(|p| p.amount_minor != 0));
}

#[test]
fn a_quickbooks_ledger_checks_every_total_and_distribution_account() {
    let gl = aging_text(QB_GL_NOW);
    let plant = |from: &str, to: &str| {
        assert_eq!(gl.matches(from).count(), 1, "{from}");
        gl.replacen(from, to, 1)
    };
    let why = |text: String| with_list(&text).err().unwrap().to_string();
    assert!(
        why(plant(
            "Total for Garden Services with sub-accounts,,,,,,,,$750.00",
            "Total for Garden Services with sub-accounts,,,,,,,,$750.01"
        ))
        .contains(
            "line 37: the Total for Garden Services row says 750.01, but its rows add up to 750.00"
        )
    );
    assert!(
        why(plant(
            "Total for Garden Services,,,,,,,,$450.00",
            "Total for Garden Services,,,,,,,,$750.00"
        ))
        .contains(
            "line 33: the Total for Garden Services row says 750.00, but its rows add up to 450.00"
        )
    );
    assert!(
        why(plant(
            ",Plants and Soil,08/02/2026",
            ",Plants & Soil,08/02/2026"
        ))
        .contains(
            "line 40: the Distribution account Plants & Soil is not the account its heading names \
             (Supplies:Plants and Soil)"
        )
    );
    assert!(
        why(plant("Utilities,,,,,,,,,", "Utility,,,,,,,,,"))
            .contains("line 43: the heading Utility is no single account in the Account List")
    );
}

// A blank Amount is never 0: only an Inventory Adjust row may have one, and it is set aside and counted.
#[test]
fn a_blank_amount_is_refused_unless_the_row_is_an_inventory_adjust() {
    let gl = aging_text(QB_GL_NOW);
    let from = ",Checking,09/01/2026,Expense,22,Delta Power & Light,,Utilities,-85.40,\"5,244.60\"";
    assert_eq!(gl.matches(from).count(), 1);
    let blank = gl.replacen(
        from,
        ",Checking,09/01/2026,Expense,22,Delta Power & Light,,Utilities,,\"5,244.60\"",
        1,
    );
    assert_eq!(
        with_list(&blank).err().unwrap().to_string(),
        "refusing this CSV file: line 10: this Expense row has a blank Amount; Quarter reads a blank Amount only on an Inventory Adjust row, \
         never as 0"
    );
    // The two blank Inventory Adjust rows (lines 18 and 28) are skipped and counted, and are not lines.
    let b = with_list(&gl).unwrap();
    assert_eq!(
        b.notes[0],
        "2 Inventory Adjust row(s) have no Amount (inventory quantity, no money): not read as lines"
    );
    assert_eq!(
        b.postings
            .iter()
            .filter(|p| p.day == date!(2026 - 10 - 01))
            .map(|p| p.amount_minor)
            .collect::<Vec<_>>(),
        [7_500, -7_500]
    );
}

// A heading names an account and holds no money: it is not a line, even with a blank Amount.
#[test]
fn a_quickbooks_heading_row_is_not_a_line() {
    let b = with_list(&aging_text(QB_GL_NOW)).unwrap();
    let rows = aging_text(QB_GL_NOW)
        .lines()
        .filter(|l| l.starts_with(',') && !l.starts_with(",Distribution"))
        .count();
    // Each posting comes from a row that begins with an empty first cell, less the two blank Inventory Adjust rows.
    assert_eq!(b.postings.len(), rows - 2);
    assert!(b.postings.iter().all(|p| p.amount_minor != 0));
}

// The vendor's own exports, read only when QUARTER_REAL_EXPORTS names the folder holding them; never in this repository.
#[test]
fn the_real_quickbooks_ledger_reads_with_its_account_list_when_given() {
    let Ok(dir) = std::env::var("QUARTER_REAL_EXPORTS") else {
        eprintln!("skipped: set QUARTER_REAL_EXPORTS to the folder of real demo-company exports");
        return;
    };
    let file = |name: &str| std::fs::read(format!("{dir}/{name}")).unwrap();
    let list = super::AccountTypes::read(
        &file("quickbooks-sample-account-list-2026-12-06.csv"),
        "USD",
    )
    .unwrap();
    let b = super::read_with_accounts(
        &file("quickbooks-sample-general-ledger-2026-01-01-to-2026-12-06.csv"),
        "USD",
        &list,
    )
    .unwrap();
    let net: BTreeMap<String, i64> = b.postings.iter().fold(BTreeMap::new(), |mut m, p| {
        *m.entry(p.account.clone()).or_default() += p.amount_minor;
        m
    });
    assert_eq!(net.values().sum::<i64>(), 0);
    let tb = read(
        &file("quickbooks-sample-trial-balance-2026-12-06.csv"),
        "USD",
    )
    .unwrap();
    let differ: Vec<String> = tb
        .accounts
        .iter()
        .filter(|a| net.get(&a.name).copied().unwrap_or(0) != a.balance_minor.unwrap_or(0))
        .map(|a| a.name.clone())
        .collect();
    assert_eq!(differ, Vec::<String>::new());
    assert_eq!((b.postings.len(), net.len()), (298, 46));
    assert_eq!(
        (
            net["Checking"],
            net["Accounts Receivable (A/R)"],
            net["Accounts Payable (A/P)"]
        ),
        (120_100, 528_152, -160_267)
    );
    assert_eq!(
        b.notes,
        [
            "8 Inventory Adjust row(s) have no Amount (inventory quantity, no money): not read as lines",
            "40 line(s) have an empty Split: each is grouped into its transaction by date, type, number and name"
        ]
    );
}
