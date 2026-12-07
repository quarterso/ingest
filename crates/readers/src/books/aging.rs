// SPDX-License-Identifier: Apache-2.0
// A receivables aging summary from QuickBooks Online or Xero: one record per customer row, every total row checked.
//
// Only customer rows become records. Every parent's Total for row and the report's own total row must equal the sum
// of the customer rows under it, column by column, or the file is refused naming the row. Each customer row's age
// columns must add up to its Total. A row Quarter does not know is refused, never skipped.

use time::Date;

use super::{AgingLine, Head, Reader, Rows, cell, major, named, stamp};
use crate::Error;
use crate::csv::{amount, at, date, refuse};
use crate::places;

// The first cell of the report's own total row.
const GRAND_TOTALS: &[&str] = &["total", "totals", "grand total"];
// The first cell of a row that closes a parent customer, followed by the parent's name.
const PARENT_TOTAL: &str = "total for ";
// Rows printed after the total that hold no money: Xero's share of the total in each column.
const NOT_MONEY: &[&str] = &["percentage of total"];
const TITLES: &[&str] = &[
    "a/r aging summary",
    "accounts receivable aging summary",
    "aged receivables summary",
];

// A receivables aging summary's header: the name column, at least one age column, and Total last.
pub(super) fn head(h: &Head, name: &str, titles: &[&str]) -> bool {
    let filled = h.cells.iter().rposition(|c| !c.is_empty());
    titles.iter().any(|t| h.title.contains(t))
        && h.cells.first().is_some_and(|c| c == name)
        && filled.is_some_and(|last| last >= 2 && h.cells[last] == "total")
}

pub(super) fn quickbooks(h: &Head) -> bool {
    head(h, "", &TITLES[..2])
}

pub(super) fn xero(h: &Head) -> bool {
    head(h, "contact", &TITLES[1..])
}

// The day the report stands at, from its title: As of December 31, 2026, As of Dec 6, 2026 or As at 31 December 2026.
pub(super) fn aging_day(title: &str) -> Result<Date, Error> {
    let mut days: Vec<Date> = Vec::new();
    for line in title.lines() {
        let line = line.trim().trim_matches('"').trim();
        let Some(rest) = ["as of ", "as at "]
            .iter()
            .find_map(|p| line.strip_prefix(p))
        else {
            continue;
        };
        let Some(day) = ["%B %d, %Y", "%B %d %Y", "%d %B %Y"]
            .iter()
            .find_map(|f| date(rest.trim(), f))
        else {
            return Err(refuse(format!(
                "the title line \"{line}\" does not give a day Quarter can read; an aging summary's title says the \
                 day it stands at, such as As of December 31, 2026"
            )));
        };
        days.push(day);
    }
    days.dedup();
    match days.as_slice() {
        [day] => Ok(*day),
        [] => Err(refuse(
            "the report does not say the day it stands at: an aging summary's title says As of and a date, such as \
             As of December 31, 2026, and this one has none. Quarter never assumes a day; export the report again \
             with its title",
        )),
        _ => Err(refuse("its title names more than one As of day")),
    }
}

// A parent customer, or the whole report: what the customer rows under it add up to, column by column.
struct Scope {
    name: String,
    line: usize,
    sums: Vec<i64>,
    // The first and last customer row under it.
    span: Option<(usize, usize)>,
    // The total rows of parents closed inside it.
    inner: Vec<usize>,
}

impl Scope {
    fn new(name: &str, line: usize, columns: usize) -> Scope {
        Scope {
            name: name.to_owned(),
            line,
            sums: vec![0; columns],
            span: None,
            inner: Vec::new(),
        }
    }

    fn add(&mut self, values: &[i64], line: usize) -> Result<(), Error> {
        for (sum, v) in self.sums.iter_mut().zip(values) {
            *sum = sum
                .checked_add(*v)
                .ok_or_else(|| at(line, "the amounts are too large to add up"))?;
        }
        self.span = Some(self.span.map_or((line, line), |(first, _)| (first, line)));
        Ok(())
    }
}

// The column letters Excel gives the 0-based column `i`.
fn letters(mut i: usize) -> String {
    let mut out = Vec::new();
    loop {
        out.push(b'A' + u8::try_from(i % 26).unwrap_or(0));
        if i < 26 {
            break;
        }
        i = i / 26 - 1;
    }
    out.reverse();
    String::from_utf8(out).unwrap_or_default()
}

// The rows a formula =SUM(B7:B12) adds, when it adds one range of its own column.
pub(super) fn summed(formula: &str, column: usize) -> Option<(usize, usize)> {
    let f = formula.trim().to_ascii_uppercase();
    let (from, to) = f.strip_prefix("SUM(")?.strip_suffix(')')?.split_once(':')?;
    let own = letters(column);
    let row = |r: &str| -> Option<usize> {
        let n = r.trim().strip_prefix(own.as_str())?;
        n.bytes()
            .all(|b| b.is_ascii_digit())
            .then(|| n.parse().ok())?
    };
    let (a, b) = (row(from)?, row(to)?);
    (a <= b).then_some((a, b))
}

impl Reader<'_> {
    // Minor units, signed as written: brackets and a minus are a credit and stay negative.
    fn signed(&self, text: &str) -> Option<i64> {
        amount(text, Some(','), '.', places(&self.currency))
    }

    fn shown(&self, minor: i64) -> String {
        let text = major(u128::from(minor.unsigned_abs()), places(&self.currency));
        if minor < 0 { format!("-{text}") } else { text }
    }

    // Each column of a total row against what the customer rows under it add up to.
    fn footed(
        &self,
        line: usize,
        row: &[String],
        scope: &Scope,
        labels: &[String],
    ) -> Result<(), Error> {
        let what = if scope.line == 0 {
            "the report's total row".to_owned()
        } else {
            format!("the Total for {} row", crate::mask(&scope.name))
        };
        for (j, (label, want)) in labels.iter().zip(&scope.sums).enumerate() {
            let text = cell(row, Some(j + 1));
            if let Some(formula) = text.strip_prefix('=') {
                // A formula adds the customer rows only when it covers exactly them and no total row between.
                let exact = summed(formula, j + 1).is_some_and(|(a, b)| {
                    Some((a, b)) == scope.span && !scope.inner.iter().any(|t| a < *t && *t < b)
                });
                if !exact {
                    return Err(at(
                        line,
                        &format!(
                            "{what} holds the formula {text} in its {label} column, which does not add exactly \
                             the customer rows above it; open the file in Excel and save it again"
                        ),
                    ));
                }
                continue;
            }
            let stated = if text.is_empty() {
                0
            } else {
                self.signed(text).ok_or_else(|| {
                    at(
                        line,
                        &format!(
                            "{what} has a {label} cell that is not an amount Quarter can read"
                        ),
                    )
                })?
            };
            if stated != *want {
                return Err(at(
                    line,
                    &format!(
                        "{what} says {label} is {}, but the customer rows under it add up to {}",
                        self.shown(stated),
                        self.shown(*want)
                    ),
                ));
            }
        }
        Ok(())
    }

    // The header's labels after the name column, the Total last, each named once.
    fn labels(&self) -> Result<Vec<String>, Error> {
        let last = self
            .header
            .iter()
            .rposition(|c| !c.trim().is_empty())
            .unwrap_or(0);
        let labels: Vec<String> = self.header[1..=last]
            .iter()
            .map(|c| c.trim().to_owned())
            .collect();
        if let Some(k) = labels.iter().position(String::is_empty) {
            return Err(refuse(format!(
                "column {} of the header has no label, so its age bucket is unknown; export the report again",
                k + 2
            )));
        }
        for (k, l) in labels.iter().enumerate() {
            if labels[..k].iter().any(|o| o.eq_ignore_ascii_case(l)) {
                return Err(refuse(format!("the header names the column {l} twice")));
            }
        }
        Ok(labels)
    }

    // A customer row's amounts, its Total last, refused unless its age columns add up to its Total.
    fn leaf(
        &self,
        line: usize,
        name: &str,
        row: &[String],
        labels: &[String],
    ) -> Result<Vec<i64>, Error> {
        let mut values = Vec::with_capacity(labels.len());
        for (j, label) in labels.iter().enumerate() {
            let text = cell(row, Some(j + 1));
            let v = if text.is_empty() {
                0
            } else if text.starts_with('=') {
                return Err(at(
                    line,
                    &format!(
                        "the {label} cell of {} is a formula Excel has not calculated; open the file in Excel \
                         and save it again",
                        crate::mask(name)
                    ),
                ));
            } else {
                self.signed(text).ok_or_else(|| {
                    at(
                        line,
                        &format!(
                            "the {label} cell of {} is not an amount Quarter can read",
                            crate::mask(name)
                        ),
                    )
                })?
            };
            values.push(v);
        }
        let buckets = labels.len() - 1;
        let across = values[..buckets]
            .iter()
            .try_fold(0_i64, |n, v| n.checked_add(*v));
        if across != Some(values[buckets]) {
            return Err(at(
                line,
                &format!(
                    "the age columns of {} add up to {}, not to its Total of {}",
                    crate::mask(name),
                    across.map_or_else(|| "too much".to_owned(), |a| self.shown(a)),
                    self.shown(values[buckets])
                ),
            ));
        }
        Ok(values)
    }

    // The customer rows, and how many rows after the total hold no money. Rows are every row after the header.
    pub(super) fn aging(&self, rows: &Rows) -> Result<(Vec<AgingLine>, usize), Error> {
        let labels = self.labels()?;
        let last = labels.len();
        let buckets = labels.len() - 1;
        let mut out: Vec<AgingLine> = Vec::new();
        let mut report = Scope::new("", 0, labels.len());
        let mut open: Vec<Scope> = Vec::new();
        let mut closed: Option<usize> = None;
        let mut not_money = 0;
        for (line, row) in rows {
            let line = *line;
            let name = cell(row, Some(0));
            let lower = name.to_lowercase();
            if row.iter().skip(last + 1).any(|c| !c.trim().is_empty()) {
                return Err(at(line, "the row has a cell past the Total column"));
            }
            let money = (1..=last).any(|i| !cell(row, Some(i)).is_empty());
            if name.is_empty() && !money {
                continue;
            }
            if name.is_empty() {
                return Err(at(line, "the row holds amounts but names no customer"));
            }
            if let Some(total) = closed {
                if NOT_MONEY.contains(&lower.as_str()) || (!money && stamp(name)) {
                    not_money += 1;
                    continue;
                }
                return Err(after(line, name, total));
            }
            if GRAND_TOTALS.contains(&lower.as_str()) {
                if let Some(o) = open.last() {
                    return Err(unknown(o));
                }
                self.footed(line, row, &report, &labels)?;
                closed = Some(line);
                continue;
            }
            if let Some(parent) = lower.strip_prefix(PARENT_TOTAL) {
                let Some(o) = open.pop().filter(|o| o.name.eq_ignore_ascii_case(parent)) else {
                    return Err(at(
                        line,
                        &format!(
                            "the row {} closes no parent customer listed above it",
                            crate::mask(name)
                        ),
                    ));
                };
                self.footed(line, row, &o, &labels)?;
                for s in open.iter_mut().chain([&mut report]) {
                    s.inner.push(line);
                }
                continue;
            }
            if !money {
                // A parent customer: its sub-customers follow until its Total for row.
                open.push(Scope::new(name, line, labels.len()));
                continue;
            }
            let values = self.leaf(line, name, row, &labels)?;
            let total_minor = values[buckets];
            for s in open.iter_mut().chain([&mut report]) {
                s.add(&values, line)?;
            }
            let parent = (!open.is_empty()).then(|| {
                open.iter()
                    .map(|o| named(&o.name).unwrap_or_default())
                    .collect::<Vec<_>>()
                    .join(":")
            });
            out.push(AgingLine {
                customer: named(name).unwrap_or_default(),
                parent,
                buckets: labels[..buckets]
                    .iter()
                    .cloned()
                    .zip(values[..buckets].iter().copied())
                    .collect(),
                total_minor,
                line,
            });
        }
        if closed.is_none() {
            return Err(unended(open.last()));
        }
        if out.is_empty() {
            return Err(refuse("the report lists no customer with an amount"));
        }
        Ok((out, not_money))
    }
}

// A report with no total row may be cut short, so it is refused, naming a parent left open.
fn unended(open: Option<&Scope>) -> Error {
    let why = match open {
        Some(o) => format!(
            "the parent customer {} on line {} is never closed, and ",
            crate::mask(&o.name),
            o.line
        ),
        None => String::new(),
    };
    refuse(format!(
        "{why}no total row (TOTAL or Total) ends the report, so Quarter cannot tell the file is whole; export the \
         full report again"
    ))
}

// A row after the report's total that Quarter does not know holds no money.
fn after(line: usize, name: &str, total: usize) -> Error {
    at(
        line,
        &format!(
            "the row {} comes after the report's total on line {total} and is not a row Quarter knows holds no money",
            crate::mask(name)
        ),
    )
}

// A row with no amounts that no Total for row closes: not a parent customer, and not a row Quarter knows.
fn unknown(o: &Scope) -> Error {
    at(
        o.line,
        &format!(
            "the row {0} holds no amounts and no Total for {0} row closes it, so Quarter does not know what it is",
            crate::mask(&o.name)
        ),
    )
}
