// SPDX-License-Identifier: Apache-2.0
// Xero's General Ledger Detail report: each account's lines for a period, as ledger_line records.
//
// Each account is headed "090 - Checking Account" and holds an Opening Balance row, its lines (the date an Excel day
// number, then Source, Description, Reference, Debit, Credit, Running Balance and the Related account), or one "No
// transactions within this period" row, then Total, Net movement and Closing Balance rows; a Total row ends the report.
// None of the summary rows is a record, but a stated Opening Balance reads as an opening_balance_line, as Account
// Transactions' does.
//
// A formula is never a stated figure, whatever value it saved: only a typed number is a stated opening, total, net
// movement or closing. What is not stated is not checked, and a total Ingest works out from the lines is called
// computed in the head line. The Running Balance column is never read. A stated total, net movement or closing that
// disagrees with the lines refuses the file, naming its row.
//
// The report has no transaction id and Xero writes a different Reference on a transaction's two sides, so lines are
// grouped by date, source and Related account (each line names the accounts on its other side), never by Reference.
// Inside a group a line pairs one to one with the line that names it back at the opposite amount; a line naming
// several accounts (an invoice) forms one entry with the lines that name it back; what is left forms one entry when it
// nets to zero. Anything else is one-sided: its other side is not in the file. Every line stays its own record, citing
// its own row.

use std::collections::{BTreeMap, HashMap};

use serde_json::{Value, json};
use time::Date;

use super::aging::{referenced, summed};
use super::transactions::{Fig, NO_CODE, day_number, heading, lacks_code};
use super::{Book, Opening, Posting, Reader, Rows, cell, named, stated};
use crate::Error;
use crate::csv::{at, refuse};

const NOTHING: &str = "no transactions within this period";
const DATE: usize = 0;
const SOURCE: usize = 1;
const DEBIT: usize = 4;
const CREDIT: usize = 5;
const RELATED: usize = 7;
pub(super) const FORMAT: &str = "xero-general-ledger-detail";
pub(super) const FORMAT_AT: &str = "xero-account-transactions";
pub(super) const ONE_SIDED: &str = "the other side of this transaction is not in the file";
const MERGED: &str = "the file does not show which lines belong together";
const REFERENCE: usize = 3;
// A leftover group is searched for a zero-sum subset only up to this many lines: the search tries every subset, 2^n of
// them, and beyond this size the reader does not guess; the lines are one-sided instead.
const SUBSET_LIMIT: usize = 12;

struct Line {
    row: usize,
    day: Date,
    source: String,
    // The account's heading as written, lower case, and the accounts its Related account cell names.
    key: String,
    name: String,
    reference: String,
    // The accounts its Related account cell names, lower case, and each as the cell wrote it.
    related: Vec<String>,
    related_raw: Vec<String>,
    amount: i64,
}

struct Acct {
    heading: String,
    name: String,
    opening: Option<(i64, usize)>,
    open_formula: bool,
    debits: i64,
    credits: i64,
    lines: usize,
    zero: Vec<usize>,
    // The first and last row of its lines.
    span: Option<(usize, usize)>,
    total: Option<usize>,
    totals_formula: bool,
    net: bool,
    closing: Fig,
}

fn norm(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

// "400 - Sales, 220 - Sales Tax" names two accounts; a comma not followed by a code belongs to the name. Each comes as
// (lower case key, the text as written).
fn accounts_named(text: &str) -> Vec<(String, String)> {
    let mut out: Vec<String> = Vec::new();
    for part in text.split(", ") {
        let coded = part
            .split_once(" - ")
            .is_some_and(|(code, _)| !code.is_empty() && !code.trim().contains(' '));
        match out.last_mut() {
            Some(last) if !coded => {
                last.push_str(", ");
                last.push_str(part);
            }
            _ => out.push(part.to_owned()),
        }
    }
    out.into_iter()
        .map(|a| (norm(&a), a.trim().to_owned()))
        .filter(|(k, _)| !k.is_empty())
        .collect()
}

impl Reader<'_> {
    pub(super) fn ledger_detail(&self, all: &Rows, book: &mut Book) -> Result<(), Error> {
        let mut lines: Vec<Line> = Vec::new();
        let mut accts: Vec<Acct> = Vec::new();
        let mut ended: Option<usize> = None;
        for (line, row) in all {
            let line = *line;
            if row.iter().all(|c| c.trim().is_empty()) {
                continue;
            }
            if let Some(end) = ended {
                return Err(at(
                    line,
                    &format!("a row comes after the report's Total on line {end}"),
                ));
            }
            let first = cell(row, Some(DATE));
            if first.eq_ignore_ascii_case("total") {
                self.detail_total(line, row, &accts)?;
                ended = Some(line);
                continue;
            }
            let others = row.iter().skip(1).any(|c| !c.trim().is_empty());
            if let Some(name) = heading(first).filter(|_| !others) {
                if let Some(open) = accts.last().filter(|a| a.total.is_none()) {
                    return Err(at(
                        line,
                        &format!(
                            "the account {} above has no Total row",
                            crate::mask(&open.heading)
                        ),
                    ));
                }
                accts.push(Acct {
                    heading: first.to_owned(),
                    name,
                    opening: None,
                    open_formula: false,
                    debits: 0,
                    credits: 0,
                    lines: 0,
                    zero: Vec::new(),
                    span: None,
                    total: None,
                    totals_formula: false,
                    net: false,
                    closing: Fig::Absent,
                });
                continue;
            }
            if lacks_code(first, others) {
                return Err(at(line, NO_CODE));
            }
            let Some(acct) = accts.last_mut() else {
                return Err(at(line, "the row comes before any account heading"));
            };
            self.acct_row(line, row, acct, &mut lines)?;
        }
        if ended.is_none() {
            return Err(refuse(
                "no Total row ends the report, so Quarter cannot tell the file is whole; export the full report again",
            ));
        }
        // Every account saying "No transactions" is a report with no record, not a refusal; no account is.
        if accts.is_empty() {
            return Err(refuse("the report holds no account"));
        }
        self.carry_detail(book, &accts, &lines)
    }

    #[allow(clippy::too_many_lines)]
    fn acct_row(
        &self,
        line: usize,
        row: &[String],
        acct: &mut Acct,
        lines: &mut Vec<Line>,
    ) -> Result<(), Error> {
        let first = cell(row, Some(DATE));
        let name = crate::mask(&acct.heading);
        let is = |word: &str| first.eq_ignore_ascii_case(word);
        if acct.total.is_none()
            && first
                .strip_prefix("Total ")
                .is_some_and(|h| h == acct.heading)
        {
            for (col, want, side) in [
                (DEBIT, acct.debits, "debit"),
                (CREDIT, acct.credits, "credit"),
            ] {
                let text = cell(row, Some(col));
                if let Some(f) = text.strip_prefix('=') {
                    acct.totals_formula = true;
                    // A SUM over a range that is not the account's lines contradicts the file and is refused; a
                    // formula of any other shape is not stated and is not checked. An account with no lines has
                    // nothing for a range to contradict.
                    if let Some(span) = acct.span {
                        let one = (span.0 == span.1).then_some(span.0);
                        let shaped = summed(f, col).is_some() || referenced(f, col).is_some();
                        let ok = !shaped
                            || summed(f, col) == Some(span)
                            || (one.is_some() && referenced(f, col) == one);
                        if !ok {
                            let rows = if span.0 == span.1 {
                                format!("row {}", span.0)
                            } else {
                                format!("rows {} to {}", span.0, span.1)
                            };
                            return Err(at(
                                line,
                                &format!(
                                    "Total for {name} is {text} but the account's lines are {rows}"
                                ),
                            ));
                        }
                    }
                } else if self.cash(text, line)? != want {
                    return Err(at(
                        line,
                        &format!(
                            "the Total row of {name} says its {side}s are {text}, which is not what its lines add up to ({})",
                            self.told(want)
                        ),
                    ));
                }
            }
            acct.total = Some(line);
            return Ok(());
        }
        if acct.total.is_some() {
            if is("net movement") && !acct.net {
                acct.net = true;
                if let Some(net) = self.stated(row, DEBIT, line)? {
                    let want = acct.debits - acct.credits;
                    if net != want {
                        return Err(at(
                            line,
                            &format!(
                                "the Net movement of {name} is {}, but its lines come to {}",
                                self.told(net),
                                self.told(want)
                            ),
                        ));
                    }
                }
                return Ok(());
            }
            if is("closing balance") && acct.closing == Fig::Absent {
                let Some(net) = self.stated(row, DEBIT, line)? else {
                    acct.closing = Fig::Formula;
                    return Ok(());
                };
                acct.closing = Fig::Stated;
                // An opening that is a formula, blank or has no row at all is not stated: nothing is left to check the
                // closing against, and no opening is guessed.
                let Some((opening, _)) = acct.opening else {
                    return Ok(());
                };
                let want = opening + acct.debits - acct.credits;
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
            return Err(at(
                line,
                &format!("a row comes after the Total row of {name}"),
            ));
        }
        if is("opening balance") {
            if acct.opening.is_some()
                || acct.open_formula
                || acct.lines > 0
                || !acct.zero.is_empty()
            {
                return Err(at(
                    line,
                    &format!("the Opening Balance of {name} is not its first row"),
                ));
            }
            match self.stated(row, DEBIT, line)? {
                Some(net) => acct.opening = Some((net, line)),
                None => acct.open_formula = true,
            }
            return Ok(());
        }
        let (dr, cr) = (
            self.line_cash(row, DEBIT, "Debit", line)?,
            self.line_cash(row, CREDIT, "Credit", line)?,
        );
        if first.is_empty()
            && cell(row, Some(2)).eq_ignore_ascii_case(NOTHING)
            && dr == 0
            && cr == 0
        {
            acct.zero.push(line);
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
        let amount = dr
            .checked_sub(cr)
            .ok_or_else(|| at(line, "the amount is too large"))?;
        acct.span = Some(acct.span.map_or((line, line), |(a, _)| (a, line)));
        acct.debits = acct
            .debits
            .checked_add(dr)
            .ok_or_else(|| at(line, "too large"))?;
        acct.credits = acct
            .credits
            .checked_add(cr)
            .ok_or_else(|| at(line, "too large"))?;
        acct.lines += 1;
        let related = accounts_named(cell(row, Some(RELATED)));
        lines.push(Line {
            row: line,
            day,
            source: cell(row, Some(SOURCE)).to_owned(),
            key: norm(&acct.heading),
            name: acct.name.clone(),
            reference: cell(row, Some(REFERENCE)).to_owned(),
            related: related.iter().map(|(k, _)| k.clone()).collect(),
            related_raw: related.into_iter().map(|(_, r)| r).collect(),
            amount,
        });
        Ok(())
    }

    // The report's own Total, when it is typed: every account's debits and credits. A formula is not stated.
    fn detail_total(&self, line: usize, row: &[String], accts: &[Acct]) -> Result<(), Error> {
        if let Some(open) = accts.last().filter(|a| a.total.is_none()) {
            return Err(at(
                line,
                &format!(
                    "the account {} has no Total row",
                    crate::mask(&open.heading)
                ),
            ));
        }
        for (col, side) in [(DEBIT, "debit"), (CREDIT, "credit")] {
            let text = cell(row, Some(col));
            if text.starts_with('=') {
                continue;
            }
            let want: i64 = accts
                .iter()
                .map(|a| if col == DEBIT { a.debits } else { a.credits })
                .sum();
            if self.cash(text, line)? != want {
                return Err(at(
                    line,
                    &format!(
                        "the report's Total says its {side}s are {text}, which is not what every account's lines add up to ({})",
                        self.told(want)
                    ),
                ));
            }
        }
        Ok(())
    }

    fn carry_detail(&self, book: &mut Book, accts: &[Acct], lines: &[Line]) -> Result<(), Error> {
        let heads: HashMap<String, String> = accts
            .iter()
            .map(|a| (norm(&a.heading), a.heading.clone()))
            .collect();
        let Entries {
            made,
            one_sided,
            merged,
        } = entries(lines, &heads).map_err(|u| {
            let rows: Vec<String> = u.rows.iter().map(ToString::to_string).collect();
            at(
                u.rows.first().copied().unwrap_or(0),
                &format!(
                    "rows {} are one transaction ({}, {}) with every side in the file, but its lines add up to {}, not 0",
                    rows.join(", "),
                    crate::mask(&u.source),
                    u.day,
                    self.told(i64::try_from(u.sum).unwrap_or(i64::MAX))
                ),
            )
        })?;
        let mut by_line: HashMap<usize, (String, &'static str)> = HashMap::new();
        for e in &made {
            let rows: Vec<usize> = e.iter().map(|&i| lines[i].row).collect();
            let low = rows.iter().copied().min().unwrap_or(0);
            let high = rows.iter().copied().max().unwrap_or(0);
            let (id, basis) = match rows.len() {
                1 => (format!("row-{low}"), "single"),
                2 => (format!("pair-{low}-{high}"), "paired"),
                _ => (format!("txn-{low}"), "paired"),
            };
            for r in rows {
                by_line.insert(r, (id.clone(), basis));
            }
        }
        for l in lines {
            let (entry, basis) = by_line.remove(&l.row).unwrap_or_default();
            book.postings.push(Posting {
                entry,
                day: l.day,
                account: l.name.clone(),
                amount_minor: l.amount,
                line: l.row,
                party: None,
                kind: named(&l.source),
                basis: Some(basis),
            });
        }
        let days = lines.iter().map(|l| l.day);
        book.span = days.clone().min().zip(days.max());
        book.openings = accts
            .iter()
            .filter_map(|a| {
                a.opening.map(|(balance_minor, line)| Opening {
                    account: a.name.clone(),
                    balance_minor,
                    line,
                })
            })
            .collect();
        if !book.openings.is_empty() {
            let (from, _) = stated(self.head.title).ok_or_else(|| {
                refuse("the report's title does not say its period, so its opening balances have no day")
            })?;
            book.opening_as_of = from.previous_day();
        }
        let zero: usize = accts.iter().map(|a| a.zero.len()).sum();
        if zero > 0 {
            book.notes.push(format!(
                "{zero} row(s) say there were no transactions within the period"
            ));
        }
        let cited: Vec<Value> = one_sided
            .iter()
            .map(|(rows, account, source, day, related)| {
                json!({"rows": rows, "account": account, "source": source, "date": day.to_string(),
                    "related": related, "note": ONE_SIDED})
            })
            .collect();
        if !cited.is_empty() {
            book.notes
                .push(format!("{} one-sided group(s): {ONE_SIDED}", cited.len()));
        }
        let joined: Vec<Value> = merged
            .iter()
            .map(|(rows, source, day)| {
                json!({"rows": rows, "source": source, "date": day.to_string(), "note": MERGED})
            })
            .collect();
        if !joined.is_empty() {
            book.notes
                .push(format!("{} merged group(s): {MERGED}", joined.len()));
        }
        book.xero = Some(
            json!({"format": FORMAT, "accounts": accts.iter().map(account_head).collect::<Vec<_>>(),
            "one_sided": cited, "merged": joined}),
        );
        Ok(())
    }
}

// What the head line says of one account: what it states, and what it leaves to formulas.
fn account_head(a: &Acct) -> Value {
    // An opening is stated or not: one that is a formula, blank or missing is never also called computed.
    let opening = if a.opening.is_some() {
        "stated"
    } else {
        "not stated"
    };
    let closing = if a.closing == Fig::Stated {
        "stated"
    } else {
        "not stated"
    };
    let check = if a.closing == Fig::Stated && a.opening.is_some() {
        "ties"
    } else {
        "not run"
    };
    let totals = if a.totals_formula {
        "computed"
    } else {
        "stated"
    };
    let mut says = Vec::new();
    if a.opening.is_none() {
        says.push("opening not stated");
    }
    if a.closing != Fig::Stated {
        says.push("closing not stated");
    }
    if a.totals_formula {
        says.push("totals not stated");
    }
    json!({"account": a.name, "opening": opening, "closing": closing, "closing_check": check,
        "totals": totals, "says": says})
}

pub(super) fn head_of(
    name: &str,
    heading: &str,
    opening: (bool, bool),
    closing: Fig,
    totals_formula: bool,
) -> Value {
    let (stated_open, open_formula) = opening;
    let a = Acct {
        heading: heading.to_owned(),
        name: name.to_owned(),
        opening: stated_open.then_some((0, 0)),
        open_formula,
        debits: 0,
        credits: 0,
        lines: 0,
        zero: Vec::new(),
        span: None,
        total: None,
        totals_formula,
        net: false,
        closing,
    };
    account_head(&a)
}

fn top(p: &mut HashMap<usize, usize>, i: usize) -> usize {
    let up = p[&i];
    if up == i {
        return i;
    }
    let t = top(p, up);
    p.insert(i, t);
    t
}

// What `entries` found: each entry's lines (indexes into `lines`, in row order), the lines whose other side is not in
// the file, and the entries that may hold more than one transaction.
struct Entries {
    made: Vec<Vec<usize>>,
    one_sided: Vec<OneSided>,
    merged: Vec<(Vec<usize>, String, Date)>,
}

type OneSided = (Vec<usize>, String, String, Date, String);

// A transaction whose every side is in the file but whose lines do not balance.
struct Unbalanced {
    rows: Vec<usize>,
    source: String,
    day: Date,
    sum: i128,
}

fn total(lines: &[Line], group: &[usize]) -> i128 {
    group.iter().map(|&i| i128::from(lines[i].amount)).sum()
}

fn gcd(a: usize, b: usize) -> usize {
    if b == 0 { a } else { gcd(b, a % b) }
}

// Lines that read alike (the same account and amount) in equal numbers are copies of one transaction: a group that is
// k exact copies is k entries, each line going to a copy in row order. Identical copies are indistinguishable, so
// every figure and every duplicate check comes out the same whichever copy a line is assigned to (decision 2).
fn copies(lines: &[Line], group: Vec<usize>) -> Vec<Vec<usize>> {
    let mut count: BTreeMap<(&str, i64), usize> = BTreeMap::new();
    for &i in &group {
        *count
            .entry((lines[i].key.as_str(), lines[i].amount))
            .or_default() += 1;
    }
    let k = count.values().copied().fold(0, gcd);
    if k <= 1 {
        return vec![group];
    }
    let mut seen: BTreeMap<(&str, i64), usize> = BTreeMap::new();
    let mut out: Vec<Vec<usize>> = vec![Vec::new(); k];
    for &i in &group {
        let key = (lines[i].key.as_str(), lines[i].amount);
        let n = seen.entry(key).or_default();
        out[*n * k / count[&key]].push(i);
        *n += 1;
    }
    out
}

// A group that nets to zero becomes one entry, unless it holds two or more lines that each name several accounts
// (two invoices): then the lines are first grouped by Reference, and when every such sub-group nets to zero each is its
// own entry (exact copies one entry each, in row order). A sub-group that does not net means the file does not show
// which lines belong together: the group stays one entry and is listed as merged, as is any entry that still holds two
// such lines.
fn settle(lines: &[Line], group: Vec<usize>, out: &mut Entries) {
    let many = |g: &[usize]| g.iter().filter(|&&i| lines[i].related.len() >= 2).count() >= 2;
    let listed = |g: &[usize]| {
        let first = &lines[g[0]];
        (
            g.iter().map(|&i| lines[i].row).collect::<Vec<_>>(),
            first.source.clone(),
            first.day,
        )
    };
    if !many(&group) {
        out.made.push(group);
        return;
    }
    let mut subs: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for &i in &group {
        subs.entry(lines[i].reference.as_str()).or_default().push(i);
    }
    if subs.values().all(|g| total(lines, g) == 0) {
        for part in subs.into_values().flat_map(|g| copies(lines, g)) {
            if many(&part) {
                out.merged.push(listed(&part));
            }
            out.made.push(part);
        }
        return;
    }
    out.merged.push(listed(&group));
    out.made.push(group);
}

// The one set of two or more accounts' lines inside `group` that nets to zero, when exactly one such set exists and the
// group has at most SUBSET_LIMIT lines. Several such sets, or a larger group, are not guessed at (decision 10).
fn only_zero_subset(lines: &[Line], group: &[usize]) -> Subset {
    let n = group.len();
    if n > SUBSET_LIMIT {
        return Subset::Several;
    }
    if n < 2 {
        return Subset::None;
    }
    let mut found: Option<u32> = None;
    for mask in 1u32..(1 << n) {
        let picked: Vec<usize> = (0..n)
            .filter(|b| mask >> b & 1 == 1)
            .map(|b| group[b])
            .collect();
        let accounts: std::collections::HashSet<&str> =
            picked.iter().map(|&i| lines[i].key.as_str()).collect();
        if accounts.len() >= 2 && total(lines, &picked) == 0 {
            if found.is_some() {
                return Subset::Several;
            }
            found = Some(mask);
        }
    }
    let Some(mask) = found else {
        return Subset::None;
    };
    Subset::One(
        (0..n)
            .filter(|b| mask >> b & 1 == 1)
            .map(|b| group[b])
            .collect(),
    )
}

enum Subset {
    None,
    One(Vec<usize>),
    Several,
}

// "Every side is in the file", for one line of a group: each account its Related cell names has a section in the file
// (it is a key of `heads`), and the group holds a line of that account that names this line's account back. A group
// is whole when every one of its lines has every side in the file. Anything else (a Related account with no section,
// or no counterpart line) leaves the line one-sided.
fn every_side(lines: &[Line], group: &[usize], heads: &HashMap<String, String>) -> bool {
    group.iter().all(|&i| {
        let l = &lines[i];
        !l.related.is_empty()
            && l.related.iter().all(|r| {
                heads.contains_key(r)
                    && group
                        .iter()
                        .any(|&j| lines[j].key == *r && lines[j].related.contains(&l.key))
            })
    })
}

// Each entry's lines (indexes into `lines`, in row order), and the lines whose other side is not in the file.
#[allow(clippy::too_many_lines)]
fn entries(lines: &[Line], heads: &HashMap<String, String>) -> Result<Entries, Unbalanced> {
    let mut buckets: BTreeMap<(Date, &str), Vec<usize>> = BTreeMap::new();
    for (i, l) in lines.iter().enumerate() {
        buckets.entry((l.day, &l.source)).or_default().push(i);
    }
    let mut out = Entries {
        made: Vec::new(),
        one_sided: Vec::new(),
        merged: Vec::new(),
    };
    for bucket in buckets.values() {
        let mut taken: HashMap<usize, bool> = bucket.iter().map(|&i| (i, false)).collect();
        let names = |i: usize, j: usize| {
            lines[i].key != lines[j].key
                && lines[i].related.contains(&lines[j].key)
                && lines[j].related.contains(&lines[i].key)
        };
        // One to one: the line in B naming A at the opposite amount. Pairing identical candidates in row order is not
        // a guess that can change an answer: the pairs are indistinguishable, every figure and every duplicate check
        // comes out the same, and each entry cites its own two rows.
        for &i in bucket {
            if taken[&i] || lines[i].related.len() != 1 {
                continue;
            }
            let other = bucket.iter().copied().find(|&j| {
                j != i
                    && !taken[&j]
                    && lines[j].related.len() == 1
                    && names(i, j)
                    && lines[j].amount == -lines[i].amount
            });
            if let Some(j) = other {
                taken.insert(i, true);
                taken.insert(j, true);
                out.made.push(vec![i, j]);
            }
        }
        // A line naming several accounts forms one entry with the lines that name it back, when they balance it.
        for &i in bucket {
            if taken[&i] || lines[i].related.len() < 2 {
                continue;
            }
            let back: Vec<usize> = bucket
                .iter()
                .copied()
                .filter(|&j| j != i && !taken[&j] && names(i, j))
                .collect();
            let sum: i128 = back
                .iter()
                .map(|&j| i128::from(lines[j].amount))
                .sum::<i128>()
                + i128::from(lines[i].amount);
            if !back.is_empty() && sum == 0 {
                let mut e = back;
                e.push(i);
                e.sort_unstable();
                for &j in &e {
                    taken.insert(j, true);
                }
                out.made.push(e);
            }
        }
        // What is left, by the accounts that name each other (and the lines naming none, together).
        let mut parent: HashMap<usize, usize> = bucket.iter().map(|&i| (i, i)).collect();
        let mut by_key: HashMap<&str, Vec<usize>> = HashMap::new();
        for &i in bucket {
            by_key.entry(lines[i].key.as_str()).or_default().push(i);
        }
        let mut none: Option<usize> = None;
        for &i in bucket {
            if lines[i].related.is_empty() {
                match none {
                    Some(n) => {
                        let (a, b) = (top(&mut parent, i), top(&mut parent, n));
                        parent.insert(a, b);
                    }
                    None => none = Some(i),
                }
            }
            for r in &lines[i].related {
                for &j in by_key.get(r.as_str()).into_iter().flatten() {
                    if names(i, j) {
                        let (a, b) = (top(&mut parent, i), top(&mut parent, j));
                        parent.insert(a, b);
                    }
                }
            }
        }
        let mut left: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for &i in bucket.iter().filter(|i| !taken[i]) {
            left.entry(top(&mut parent, i)).or_default().push(i);
        }
        for group in left.into_values() {
            if total(lines, &group) == 0 {
                // The file cannot tell which lines belong to which payment; no amount is merged or lost.
                settle(lines, group, &mut out);
                continue;
            }
            // A split payment with a stray line: when exactly one set of lines nets to zero, it is one entry and the
            // rest are one-sided.
            let found = only_zero_subset(lines, &group);
            let rest = if let Subset::One(subset) = found {
                let rest: Vec<usize> = group
                    .iter()
                    .copied()
                    .filter(|i| !subset.contains(i))
                    .collect();
                settle(lines, subset, &mut out);
                rest
            } else if matches!(found, Subset::None) && every_side(lines, &group, heads) {
                // Every side of this transaction is in the file and its lines do not balance: refused, not guessed.
                let first = &lines[group[0]];
                return Err(Unbalanced {
                    rows: group.iter().map(|&i| lines[i].row).collect(),
                    source: first.source.clone(),
                    day: first.day,
                    sum: total(lines, &group),
                });
            } else {
                group
            };
            let mut by_account: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
            for &i in &rest {
                out.made.push(vec![i]);
                by_account.entry(lines[i].key.as_str()).or_default().push(i);
            }
            for members in by_account.values() {
                let first = &lines[members[0]];
                // Each Related account as the matching account heading writes it, so a reader of the head compares
                // exact strings whatever case the Related cell used; a name with no section stays as written.
                let mut related: Vec<String> = Vec::new();
                for &i in members {
                    for (k, raw) in lines[i].related.iter().zip(&lines[i].related_raw) {
                        let shown = heads.get(k).unwrap_or(raw);
                        if !related.contains(shown) {
                            related.push(shown.clone());
                        }
                    }
                }
                out.one_sided.push((
                    members.iter().map(|&i| lines[i].row).collect(),
                    first.name.clone(),
                    first.source.clone(),
                    first.day,
                    related.join("; "),
                ));
            }
        }
    }
    out.made
        .sort_by_key(|e| e.iter().map(|&i| lines[i].row).min());
    out.one_sided.sort_by_key(|o| o.0.first().copied());
    out.merged.sort_by_key(|m| m.0.first().copied());
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::accounts_named;

    #[test]
    fn a_related_account_cell_splits_on_codes_not_on_commas() {
        assert_eq!(
            accounts_named("400 - Sales, 220 - Sales Tax"),
            [
                ("400 - sales".to_owned(), "400 - Sales".to_owned()),
                ("220 - sales tax".to_owned(), "220 - Sales Tax".to_owned())
            ]
        );
        assert_eq!(
            accounts_named("400 - Sales, Gifts"),
            [(
                "400 - sales, gifts".to_owned(),
                "400 - Sales, Gifts".to_owned()
            )]
        );
        assert_eq!(accounts_named("").len(), 0);
    }
}
