// SPDX-License-Identifier: Apache-2.0
// Xero report exports: debits read as positive, credits as negative.

use super::{Dialect, Head, Report, System};

pub(super) const DIALECT: Dialect = Dialect {
    system: System::Xero,
    edition: "Xero",
    date_format: "%d %b %Y",
    date: &["date"],
    kind: &["source"],
    num: &["reference"],
    party: &["contact"],
    account: &["account"],
    split: &[],
    amount: &[],
    // The year-to-date pair is the US trial balance's; its comparison column (a past day) is never read.
    debit: &["debit", "debit - year to date"],
    credit: &["credit", "credit - year to date"],
    journal: &["journal number"],
    list_name: &["*name", "name"],
    list_type: &["*type", "type"],
    as_of: ("as at ", "%d %B %Y"),
    coded: true,
    types: &[&[
        ("receivable invoice", "invoice", 0),
        ("receivable payment", "payment", 1),
        ("receive money", "payment", 1),
        ("receivable credit note", "refund", 0),
        ("payable invoice", "bill", 0),
        ("payable payment", "bill_payment", -1),
        ("spend money", "payment", -1),
        ("bank transfer", "transfer", 0),
    ]],
    detect,
};

// How a US Xero report's title names its day, as As of December 31, 2026.
pub(super) const US_AS_OF: (&str, &str) = ("as of ", "%B %d, %Y");

// Xero's Account Transactions report, known by its title and its exact header.
const ACCOUNT_TRANSACTIONS: &[&str] = &[
    "date",
    "contact",
    "description",
    "reference",
    "gross",
    "debit",
    "credit",
    "running balance",
    "related account",
];

// Xero's General Ledger Detail report, known by its title and its exact header.
const LEDGER_DETAIL: &[&str] = &[
    "date",
    "source",
    "description",
    "reference",
    "debit",
    "credit",
    "running balance",
    "related account",
];

fn detect(h: &Head) -> Option<Report> {
    let filled = h
        .cells
        .iter()
        .rposition(|c| !c.is_empty())
        .map_or(0, |i| i + 1);
    if h.title.contains("account transactions") && h.cells[..filled] == *ACCOUNT_TRANSACTIONS {
        return Some(Report::AccountTransactions);
    }
    if h.title.contains("general ledger detail") && h.cells[..filled] == *LEDGER_DETAIL {
        return Some(Report::GeneralLedgerDetail);
    }
    if super::aging::xero(h) {
        return Some(Report::ArAgingSummary);
    }
    if super::aging::xero_payable(h) {
        return Some(Report::ApAgingSummary);
    }
    let has = |names: &[&str]| h.has(names);
    if has(&["*code", "code"]) && has(DIALECT.list_name) && has(DIALECT.list_type) {
        return Some(Report::AccountList);
    }
    let entries = has(DIALECT.debit) && has(DIALECT.credit);
    if !entries {
        return None;
    }
    if !has(DIALECT.date) {
        return (has(DIALECT.account)
            && h.title.contains("trial balance")
            && (h.title.contains(DIALECT.as_of.0) || h.title.contains(US_AS_OF.0)))
        .then_some(Report::TrialBalance);
    }
    if !has(DIALECT.kind) {
        return None;
    }
    Some(if has(DIALECT.journal) && has(DIALECT.account) {
        Report::Journal
    } else {
        Report::GeneralLedger
    })
}
