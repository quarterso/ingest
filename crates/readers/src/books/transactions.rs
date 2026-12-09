// SPDX-License-Identifier: Apache-2.0
// Xero's Account Transactions report: each account's lines for a period, as ledger_line records.
//
// The report heads each account "090 - Checking Account". A balance-sheet account opens with an Opening Balance row and
// ends with a Closing Balance row; an income or expense account has neither. Each account ends with a Total row of SUM
// formulas over its lines (or one cell, when it has one line), and the report ends with a Total row adding the
// accounts' Total rows. An account with no lines in the period shows one "No transactions within this period" row of
// zeros, counted and skipped.
//
// The Opening Balance row is never a ledger line: it reads as the account's opening balance, as of the day before the
// period. Each account is checked: its lines must add up to its Total row, and its opening plus its lines to its
// stated Closing Balance, or the file is refused naming the account. Xero writes each date as an Excel day number in a
// date format, which the workbook reader turns into 2026-10-06 by the workbook's own date system (1900 or 1904). A
// bare day number with no date format is refused: once the workbook is read as CSV its date system is gone, and the
// same number is a day four years apart in the two systems.
//
// The report has no transaction id and no transaction type, so each line's `transaction_type` is null. Two rows share
// an entry only when they pair exactly: the same day, Contact and Reference, opposite amounts, and each row's Related
// account naming the other row's account, with exactly one such partner each. Such a pair's lines carry
// entry_basis "paired". Every other row is its own entry, with entry_basis "single": a real line whose partner is
// unknown, not a complete entry.

use std::collections::{BTreeMap, HashMap};

use serde_json::json;
use time::Date;

use super::aging::{letters, referenced, summed};
use super::{Book, Opening, Posting, Reader, Rows, cell, major, named, stated};
use crate::Error;
use crate::csv::{amount, at, date, refuse};
use crate::places;

const NOTHING: &str = "no transactions within this period";
// The columns, by place in the exact header the report is known by.
const DATE: usize = 0;
const CONTACT: usize = 1;
const REFERENCE: usize = 3;
const DEBIT: usize = 5;
const CREDIT: usize = 6;
const RELATED: usize = 8;

// One line, before its entry is known.
struct Line {
    row: usize,
    day: Date,
    account: String,
    contact: String,
    reference: String,
    related: String,
    amount: i64,
}

// One account's part of the report.
struct Part {
    heading: String,
    account: String,
    opening: Option<(i64, usize)>,
    // The first and last of its lines, its lines' debits and credits, and its zero rows.
    span: Option<(usize, usize)>,
    debits: i64,
    credits: i64,
    zero: Vec<usize>,
    total: Option<usize>,
    // What the account states, and what it leaves to a formula (a formula is never a stated figure).
    open_formula: bool,
    totals_formula: bool,
    closing: Fig,
}

// An account's Closing Balance row: absent, a formula (not stated), or a typed number the lines were checked against.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Fig {
    Absent,
    Formula,
    Stated,
}

// "090 - Checking Account" names the account Checking Account; None for any other text.
pub(super) fn heading(text: &str) -> Option<String> {
    let (code, name) = text.split_once(" - ")?;
    (!code.is_empty() && !code.contains(' ') && !name.trim().is_empty())
        .then(|| name.trim().to_owned())
}

pub(super) const NO_CODE: &str = "this row has only a first cell and is no total or balance: it looks like an account heading that lacks its code (an account heading reads \"code - name\")";

// A row with only its first cell filled that is no heading, total, balance or date: an account heading without its code.
pub(super) fn lacks_code(first: &str, others: bool) -> bool {
    let word = ["opening balance", "closing balance", "net movement"]
        .iter()
        .any(|w| first.eq_ignore_ascii_case(w));
    !others
        && !first.is_empty()
        && !word
        && !first.starts_with("Total ")
        && !first.starts_with('=')
        && day_number(first).is_none()
}

// A Date cell: the day the workbook reader wrote for a date-formatted cell, as 2026-10-06.
pub(super) fn day_number(text: &str) -> Option<Date> {
    date(text.trim(), "%Y-%m-%d")
}

impl Reader<'_> {
    pub(super) fn cash(&self, text: &str, line: usize) -> Result<i64, Error> {
        if text.is_empty() {
            return Ok(0);
        }
        amount(text, Some(','), '.', places(&self.currency))
            .ok_or_else(|| at(line, "a debit or credit is not an amount Quarter can read"))
    }

    // A line's Debit or Credit cell: an amount, or nothing. A formula is never read as an amount.
    pub(super) fn line_cash(
        &self,
        row: &[String],
        col: usize,
        label: &str,
        line: usize,
    ) -> Result<i64, Error> {
        let text = cell(row, Some(col));
        if text.starts_with('=') {
            return Err(at(
                line,
                &format!(
                    "the {label} of this row is a formula; a formula is never read as an amount"
                ),
            ));
        }
        self.cash(text, line)
    }

    // A line dated outside the period the report's title states is refused, naming the row and the period.
    pub(super) fn in_period(&self, day: Date, line: usize) -> Result<(), Error> {
        match stated(self.head.title) {
            Some((from, to)) if day < from || day > to => Err(at(
                line,
                &format!(
                    "the line is dated {day}, outside the report's period ({from} to {to}); a line outside the period is refused"
                ),
            )),
            _ => Ok(()),
        }
    }

    pub(super) fn told(&self, minor: i64) -> String {
        let text = major(u128::from(minor.unsigned_abs()), places(&self.currency));
        if minor < 0 { format!("-{text}") } else { text }
    }

    // A summary row's Debit less Credit, or None when either cell is a formula: a formula is never a stated figure,
    // whatever value it saved.
    pub(super) fn stated(
        &self,
        row: &[String],
        at_debit: usize,
        line: usize,
    ) -> Result<Option<i64>, Error> {
        let (dr, cr) = (cell(row, Some(at_debit)), cell(row, Some(at_debit + 1)));
        if dr.starts_with('=') || cr.starts_with('=') || (dr.is_empty() && cr.is_empty()) {
            return Ok(None);
        }
        let net = self.cash(dr, line)?.checked_sub(self.cash(cr, line)?);
        net.map(Some)
            .ok_or_else(|| at(line, "the amount is too large"))
    }

    // An account's Total row: its debit and credit each the lines' sum, as a SUM over exactly its lines, one cell
    // naming its one line (or its one zero row), or a stated amount. A formula of any other shape is not stated, and
    // is not checked.
    fn part_total(&self, line: usize, row: &[String], part: &mut Part) -> Result<(), Error> {
        for (col, want, side) in [
            (DEBIT, part.debits, "debit"),
            (CREDIT, part.credits, "credit"),
        ] {
            let text = cell(row, Some(col));
            let ok = if let Some(f) = text.strip_prefix('=') {
                part.totals_formula = true;
                let one = match (part.span, part.zero.as_slice()) {
                    (Some((a, b)), _) if a == b => Some(a),
                    (None, [z]) => Some(*z),
                    _ => None,
                };
                let shaped = summed(f, col).is_some() || referenced(f, col).is_some();
                !shaped
                    || summed(f, col) == part.span
                    || (one.is_some() && referenced(f, col) == one)
            } else {
                self.cash(text, line)? == want
            };
            if !ok && text.starts_with('=') {
                let rows = match (part.span, part.zero.as_slice()) {
                    (Some((a, b)), _) if a != b => format!("rows {a} to {b}"),
                    (Some((a, _)), _) => format!("row {a}"),
                    (None, [a, ..]) => format!("row {a}"),
                    (None, []) => "none".to_owned(),
                };
                return Err(at(
                    line,
                    &format!(
                        "Total for {} is {text} but the account's lines are {rows}",
                        crate::mask(&part.heading)
                    ),
                ));
            }
            if !ok {
                return Err(at(
                    line,
                    &format!(
                        "the Total row of {} says its {side}s are {text}, which is not what its lines add up to ({})",
                        crate::mask(&part.heading),
                        self.told(want)
                    ),
                ));
            }
        }
        Ok(())
    }

    // The report: each account's lines as postings, its opening balance, and every total checked.
    pub(super) fn account_transactions(&self, all: &Rows, book: &mut Book) -> Result<(), Error> {
        let mut lines: Vec<Line> = Vec::new();
        let mut parts: Vec<Part> = Vec::new();
        let mut zero_rows = 0;
        let mut ended: Option<usize> = None;
        for (line, row) in all {
            let line = *line;
            let first = cell(row, Some(DATE));
            let filled = row.iter().any(|c| !c.trim().is_empty());
            if !filled {
                continue;
            }
            if let Some(end) = ended {
                return Err(at(
                    line,
                    &format!("a row comes after the report's Total on line {end}"),
                ));
            }
            if first.eq_ignore_ascii_case("total") {
                self.report_total(line, row, &parts)?;
                ended = Some(line);
                continue;
            }
            let others = row.iter().skip(1).any(|c| !c.trim().is_empty());
            if let Some(account) = heading(first).filter(|_| !others) {
                if let Some(open) = parts.last().filter(|p| p.total.is_none()) {
                    return Err(at(
                        line,
                        &format!(
                            "the account {} above has no Total row",
                            crate::mask(&open.heading)
                        ),
                    ));
                }
                parts.push(Part {
                    heading: first.to_owned(),
                    account,
                    opening: None,
                    span: None,
                    debits: 0,
                    credits: 0,
                    zero: Vec::new(),
                    total: None,
                    open_formula: false,
                    totals_formula: false,
                    closing: Fig::Absent,
                });
                continue;
            }
            if lacks_code(first, others) {
                return Err(at(line, NO_CODE));
            }
            let Some(part) = parts.last_mut() else {
                return Err(at(line, "the row comes before any account heading"));
            };
            self.part_row(line, row, part, &mut lines, &mut zero_rows)?;
        }
        if ended.is_none() {
            return Err(refuse(
                "no Total row ends the report, so Quarter cannot tell the file is whole; export the full report again",
            ));
        }
        // Every account saying "No transactions" is a report with no record, not a refusal; no account is.
        if parts.is_empty() {
            return Err(refuse("the report holds no account"));
        }
        self.carry(book, &parts, &lines, zero_rows)
    }

    #[allow(clippy::too_many_lines)]
    // One row of an account's part: its Opening Balance, a line, a zero row, its Total row or its Closing Balance.
    fn part_row(
        &self,
        line: usize,
        row: &[String],
        part: &mut Part,
        lines: &mut Vec<Line>,
        zero_rows: &mut usize,
    ) -> Result<(), Error> {
        let first = cell(row, Some(DATE));
        let name = crate::mask(&part.heading);
        if part.total.is_none()
            && first
                .strip_prefix("Total ")
                .is_some_and(|h| h == part.heading)
        {
            self.part_total(line, row, part)?;
            part.total = Some(line);
            return Ok(());
        }
        if part.total.is_some() {
            if !first.eq_ignore_ascii_case("closing balance") {
                return Err(at(
                    line,
                    &format!("a row comes after the Total row of {name}"),
                ));
            }
            let Some(net) = self.stated(row, DEBIT, line)? else {
                part.closing = Fig::Formula;
                return Ok(());
            };
            part.closing = Fig::Stated;
            // An opening that is a formula, blank or has no row at all is not stated: nothing is left to check the
            // closing against, and no opening is guessed.
            let Some((opening, _)) = part.opening else {
                return Ok(());
            };
            let want = opening + part.debits - part.credits;
            if net != want {
                return Err(at(
                    line,
                    &format!(
                        "the Closing Balance of {name} is {}, but its opening and its lines come to {}",
                        self.told(net),
                        self.told(want)
                    ),
                ));
            }
            return Ok(());
        }
        if first.eq_ignore_ascii_case("opening balance") {
            if part.opening.is_some()
                || part.open_formula
                || part.span.is_some()
                || !part.zero.is_empty()
            {
                return Err(at(
                    line,
                    &format!("the Opening Balance of {name} is not its first row"),
                ));
            }
            match self.stated(row, DEBIT, line)? {
                Some(net) => part.opening = Some((net, line)),
                None => part.open_formula = true,
            }
            return Ok(());
        }
        let (dr, cr) = (
            self.line_cash(row, DEBIT, "Debit", line)?,
            self.line_cash(row, CREDIT, "Credit", line)?,
        );
        let net = dr
            .checked_sub(cr)
            .ok_or_else(|| at(line, "the amount is too large"))?;
        if first.is_empty()
            && cell(row, Some(2)).eq_ignore_ascii_case(NOTHING)
            && dr == 0
            && cr == 0
        {
            part.zero.push(line);
            *zero_rows += 1;
            return Ok(());
        }
        let Some(day) = day_number(first) else {
            if first.starts_with('=') {
                return Err(at(
                    line,
                    &format!(
                        "the Date of the row under {name} is a formula; a formula is never read as a date"
                    ),
                ));
            }
            return Err(at(
                line,
                &format!(
                    "the row under {name} is not a line, a total or a balance Quarter knows: its Date is not a date \
                     (a bare day number with no date format is refused, since its date system is not known)"
                ),
            ));
        };
        self.in_period(day, line)?;
        part.span = Some(part.span.map_or((line, line), |(a, _)| (a, line)));
        part.debits = part
            .debits
            .checked_add(dr)
            .ok_or_else(|| at(line, "too large"))?;
        part.credits = part
            .credits
            .checked_add(cr)
            .ok_or_else(|| at(line, "too large"))?;
        lines.push(Line {
            row: line,
            day,
            account: part.account.clone(),
            contact: cell(row, Some(CONTACT)).to_owned(),
            reference: cell(row, Some(REFERENCE)).to_owned(),
            related: heading(cell(row, Some(RELATED))).unwrap_or_default(),
            amount: net,
        });
        Ok(())
    }

    // The report's own Total: each of debit and credit a SUM naming exactly every account's Total row, or stated
    // equal to all the lines.
    fn report_total(&self, line: usize, row: &[String], parts: &[Part]) -> Result<(), Error> {
        if let Some(open) = parts.last().filter(|p| p.total.is_none()) {
            return Err(at(
                line,
                &format!(
                    "the account {} has no Total row",
                    crate::mask(&open.heading)
                ),
            ));
        }
        let totals: Vec<usize> = parts.iter().filter_map(|p| p.total).collect();
        for (col, side) in [(DEBIT, "debit"), (CREDIT, "credit")] {
            let text = cell(row, Some(col));
            let ok = if let Some(f) = text.strip_prefix('=') {
                let own = letters(col);
                let up = f.trim().to_ascii_uppercase();
                let list = up
                    .strip_prefix("SUM(")
                    .and_then(|f| f.strip_suffix(')'))
                    .unwrap_or(&up);
                let named: Option<Vec<usize>> = list
                    .split(',')
                    .map(|r| {
                        r.trim()
                            .strip_prefix(own.as_str())
                            .and_then(|n| n.parse().ok())
                    })
                    .collect();
                // A formula of any other shape is not stated, and is not checked.
                named.is_none_or(|mut n| {
                    n.sort_unstable();
                    n == totals
                })
            } else {
                // A stated total is every account's lines' debits (or credits) as written.
                let want: i64 = parts
                    .iter()
                    .map(|p| if col == DEBIT { p.debits } else { p.credits })
                    .sum();
                self.cash(text, line)? == want
            };
            if !ok {
                return Err(at(
                    line,
                    &format!(
                        "the report's Total says its {side}s are {text}, which is not every account's Total row"
                    ),
                ));
            }
        }
        Ok(())
    }

    // The lines as postings, each paired or single, and the openings as of the day before the period.
    fn carry(
        &self,
        book: &mut Book,
        parts: &[Part],
        lines: &[Line],
        zero_rows: usize,
    ) -> Result<(), Error> {
        let partners = pairs(lines);
        let paired = partners.iter().filter(|p| p.is_some()).count();
        for (i, l) in lines.iter().enumerate() {
            let (entry, basis) = match partners[i] {
                Some(j) => {
                    let (a, b) = (l.row.min(lines[j].row), l.row.max(lines[j].row));
                    (format!("pair-{a}-{b}"), "paired")
                }
                None => (format!("row-{}", l.row), "single"),
            };
            book.postings.push(Posting {
                entry,
                day: l.day,
                account: l.account.clone(),
                amount_minor: l.amount,
                line: l.row,
                party: named(&l.contact),
                kind: None,
                basis: Some(basis),
            });
        }
        let days = lines.iter().map(|l| l.day);
        book.span = days.clone().min().zip(days.max());
        book.openings = parts
            .iter()
            .filter_map(|p| {
                p.opening.map(|(balance_minor, line)| Opening {
                    account: p.account.clone(),
                    balance_minor,
                    line,
                })
            })
            .collect();
        book.xero = Some(json!({"format": super::ledger_detail::FORMAT_AT,
            "accounts": parts.iter().map(|p| super::ledger_detail::head_of(&p.account, &p.heading,
                (p.opening.is_some(), p.open_formula), p.closing, p.totals_formula)).collect::<Vec<_>>()}));
        if !book.openings.is_empty() {
            let (from, _) = stated(self.head.title).ok_or_else(|| {
                refuse("the report's title does not say its period, so its opening balances have no day")
            })?;
            book.opening_as_of = from.previous_day();
        }
        book.notes.push(format!(
            "entries are paired from Related account, not from a transaction id: {paired} rows paired, {} single",
            lines.len() - paired
        ));
        if zero_rows > 0 {
            book.notes.push(format!(
                "{zero_rows} row(s) say there were no transactions within the period"
            ));
        }
        Ok(())
    }
}

// Each line's exact partner, if it has exactly one and is that partner's only one.
fn pairs(lines: &[Line]) -> Vec<Option<usize>> {
    let mut by: BTreeMap<(Date, &str, &str), Vec<usize>> = BTreeMap::new();
    for (i, l) in lines.iter().enumerate() {
        by.entry((l.day, &l.contact, &l.reference))
            .or_default()
            .push(i);
    }
    let fits = |a: &Line, b: &Line| {
        a.amount == -b.amount
            && a.amount != 0
            && a.account != b.account
            && a.related == b.account
            && b.related == a.account
    };
    let mut candidates: HashMap<usize, Vec<usize>> = HashMap::new();
    for same in by.values() {
        for &i in same {
            let found: Vec<usize> = same
                .iter()
                .copied()
                .filter(|&j| j != i && fits(&lines[i], &lines[j]))
                .collect();
            candidates.insert(i, found);
        }
    }
    (0..lines.len())
        .map(|i| match candidates.get(&i).map(Vec::as_slice) {
            Some([j]) if candidates.get(j).map(Vec::as_slice) == Some(&[i]) => Some(*j),
            _ => None,
        })
        .collect()
}
