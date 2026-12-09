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

use super::transactions::{Fig, day_number, heading};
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

struct Line {
    row: usize,
    day: Date,
    source: String,
    // The account's heading as written, lower case, and the accounts its Related account cell names.
    key: String,
    name: String,
    related: Vec<String>,
    related_shown: String,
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
    zero: usize,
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

// "400 - Sales, 220 - Sales Tax" names two accounts; a comma not followed by a code belongs to the name.
fn accounts_named(text: &str) -> Vec<String> {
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
        .map(|a| norm(&a))
        .filter(|a| !a.is_empty())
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
                    zero: 0,
                    total: None,
                    totals_formula: false,
                    net: false,
                    closing: Fig::Absent,
                });
                continue;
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
        if lines.is_empty() {
            return Err(refuse("the report holds no transaction line"));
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
                if text.starts_with('=') {
                    acct.totals_formula = true;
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
                // An opening that is a formula is not stated: nothing is left to check the closing against.
                if acct.open_formula {
                    return Ok(());
                }
                let want = acct.opening.map_or(0, |(o, _)| o) + acct.debits - acct.credits;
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
            if acct.opening.is_some() || acct.open_formula || acct.lines > 0 || acct.zero > 0 {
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
            self.cash(cell(row, Some(DEBIT)), line)?,
            self.cash(cell(row, Some(CREDIT)), line)?,
        );
        if first.is_empty()
            && cell(row, Some(2)).eq_ignore_ascii_case(NOTHING)
            && dr == 0
            && cr == 0
        {
            acct.zero += 1;
            return Ok(());
        }
        let Some(day) = day_number(first) else {
            return Err(at(
                line,
                &format!(
                    "the row under {name} is not a line, a total or a balance Quarter knows: its Date is not a date \
                     (a bare day number with no date format is refused, since its date system is not known)"
                ),
            ));
        };
        let amount = dr
            .checked_sub(cr)
            .ok_or_else(|| at(line, "the amount is too large"))?;
        acct.debits = acct
            .debits
            .checked_add(dr)
            .ok_or_else(|| at(line, "too large"))?;
        acct.credits = acct
            .credits
            .checked_add(cr)
            .ok_or_else(|| at(line, "too large"))?;
        acct.lines += 1;
        let related = cell(row, Some(RELATED));
        lines.push(Line {
            row: line,
            day,
            source: cell(row, Some(SOURCE)).to_owned(),
            key: norm(&acct.heading),
            name: acct.name.clone(),
            related: accounts_named(related),
            related_shown: related.to_owned(),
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
        let (made, one_sided) = entries(lines);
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
        let zero: usize = accts.iter().map(|a| a.zero).sum();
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
        book.xero = Some(
            json!({"format": FORMAT, "accounts": accts.iter().map(account_head).collect::<Vec<_>>(),
            "one_sided": cited}),
        );
        Ok(())
    }
}

// What the head line says of one account: what it states, and what it leaves to formulas.
fn account_head(a: &Acct) -> Value {
    let opening = if a.opening.is_some() {
        "stated"
    } else if a.open_formula && a.closing == Fig::Stated {
        "computed"
    } else {
        "not stated"
    };
    let closing = if a.closing == Fig::Stated {
        "stated"
    } else {
        "not stated"
    };
    let check = if a.closing == Fig::Stated && !a.open_formula {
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
        zero: 0,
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

type OneSided = (Vec<usize>, String, String, Date, String);

// Each entry's lines (indexes into `lines`, in row order), and the lines whose other side is not in the file.
#[allow(clippy::too_many_lines)]
fn entries(lines: &[Line]) -> (Vec<Vec<usize>>, Vec<OneSided>) {
    let mut buckets: BTreeMap<(Date, &str), Vec<usize>> = BTreeMap::new();
    for (i, l) in lines.iter().enumerate() {
        buckets.entry((l.day, &l.source)).or_default().push(i);
    }
    let mut made: Vec<Vec<usize>> = Vec::new();
    let mut one_sided: Vec<OneSided> = Vec::new();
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
                made.push(vec![i, j]);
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
                made.push(e);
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
            let sum: i128 = group.iter().map(|&i| i128::from(lines[i].amount)).sum();
            if sum == 0 {
                // The file cannot tell which lines belong to which payment; no amount is merged or lost.
                made.push(group);
                continue;
            }
            let mut by_account: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
            for &i in &group {
                made.push(vec![i]);
                by_account.entry(lines[i].key.as_str()).or_default().push(i);
            }
            for members in by_account.values() {
                let first = &lines[members[0]];
                let mut related: Vec<&str> = Vec::new();
                for &i in members {
                    let shown = lines[i].related_shown.as_str();
                    if !related.contains(&shown) {
                        related.push(shown);
                    }
                }
                one_sided.push((
                    members.iter().map(|&i| lines[i].row).collect(),
                    first.name.clone(),
                    first.source.clone(),
                    first.day,
                    related.join("; "),
                ));
            }
        }
    }
    made.sort_by_key(|e| e.iter().map(|&i| lines[i].row).min());
    one_sided.sort_by_key(|o| o.0.first().copied());
    (made, one_sided)
}

#[cfg(test)]
mod tests {
    use super::accounts_named;

    #[test]
    fn a_related_account_cell_splits_on_codes_not_on_commas() {
        assert_eq!(
            accounts_named("400 - Sales, 220 - Sales Tax"),
            ["400 - sales", "220 - sales tax"]
        );
        assert_eq!(accounts_named("400 - Sales, Gifts"), ["400 - sales, gifts"]);
        assert_eq!(accounts_named(""), Vec::<String>::new());
    }
}
