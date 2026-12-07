// SPDX-License-Identifier: Apache-2.0
// QuickBooks Online's current general ledger, with a Distribution account column, read through its Account List.
//
// This ledger writes each Amount in its account's own sense: a 300.00 bill is +300.00 under Accounts Payable, a
// credit, and +300.00 under the expense, a debit. Nothing in the ledger says which accounts sit on which side, so it
// is read only with the Account List (--accounts), whose Type column gives each account's side by the table below. A
// Type not in the table is refused, naming it. Without the list the ledger is refused, naming the export to run.
//
// Each account is headed by its last name only ("Plants and Soil"), and a parent's sub-accounts follow it, closed by
// "Total for X with sub-accounts". Two accounts may share a last name under different parents, so each heading is
// resolved to the Account List's full path ("Landscaping Services:Job Materials:Plants and Soil") among the headings
// still open; a heading that names no such account, or more than one, is refused. Each row's Distribution account
// must be its heading's last name. Every "Total for X" must equal X's own rows, and every "Total for X with
// sub-accounts" X's rows and all its sub-accounts' rows, as written; a mismatch is refused, naming the row.
//
// A blank Amount is never read as 0. Headings and Total for rows are structure, not lines. Under a heading, a row with
// a blank Amount is set aside only when its Transaction type is in BLANK_AMOUNT_TYPES (QuickBooks writes an inventory
// quantity adjustment that way, with no money): it is not a line, and it is counted in a note. Any other row with a
// blank Amount is refused, naming its line. A row with an empty Split is a line like any other: it is grouped into its
// transaction by its date, type, number and name, as a ledger without a Split column is, and it is counted in a note.

use std::collections::{BTreeMap, HashMap};

use super::{
    Book, Head, Reader, Report, Rows, System, amount, at, cell, major, read, refuse, stamp,
};
use crate::Error;
use crate::places;

pub(super) const NEEDS_LIST: &str = "import the account list first: in QuickBooks Online open Reports, run Account \
     List, export it as CSV, and give it with --accounts FILE";

// Each QuickBooks Online account Type and the side its balance sits on: 1 debit, -1 credit.
const TYPE_SIDES: &[(&str, i64)] = &[
    ("bank", 1),
    ("accounts receivable (a/r)", 1),
    ("other current assets", 1),
    ("fixed assets", 1),
    ("other assets", 1),
    ("accounts payable (a/p)", -1),
    ("credit card", -1),
    ("other current liabilities", -1),
    ("long term liabilities", -1),
    ("equity", -1),
    ("income", -1),
    ("other income", -1),
    ("cost of goods sold", 1),
    ("expenses", 1),
    ("other expense", 1),
];

// The Transaction types QuickBooks writes with a blank Amount, as the real export writes them: an inventory quantity
// adjustment moves no money. Only these rows may have a blank Amount.
const BLANK_AMOUNT_TYPES: &[&str] = &["Inventory Adjust"];

// The ledger's own layout: a header that names the Distribution account column.
pub(super) fn layout(h: &Head) -> bool {
    h.has(&["distribution account"])
}

// A QuickBooks Account List: each account's full path and the side its Type puts it on.
pub struct AccountTypes {
    sides: BTreeMap<String, i64>,
}

impl AccountTypes {
    // Reads the Account List export; refuses another file, and any Type not in the table, naming it.
    pub fn read(bytes: &[u8], currency: &str) -> Result<AccountTypes, Error> {
        let list = read(bytes, currency)?;
        if list.report != Report::AccountList || list.system != System::QuickBooks {
            return Err(refuse(
                "--accounts takes the QuickBooks Online Account List export (Reports, Account List, export as CSV)",
            ));
        }
        let mut sides = BTreeMap::new();
        for a in &list.accounts {
            let side = TYPE_SIDES
                .iter()
                .find(|(t, _)| a.kind.eq_ignore_ascii_case(t))
                .map(|(_, s)| *s)
                .ok_or_else(|| {
                    at(
                        a.line,
                        &format!(
                            "the Account List gives {} the type {}, which is not in Quarter's table of QuickBooks \
                             types, so its side is unknown",
                            crate::mask(&a.name),
                            crate::mask(&a.kind)
                        ),
                    )
                })?;
            sides.insert(a.name.clone(), side);
        }
        Ok(AccountTypes { sides })
    }

    // The side an account's type puts it on, as the word the ledger reader takes: "debit" or "credit".
    pub fn side(&self, account: &str) -> Option<String> {
        self.sides
            .get(account)
            .map(|s| if *s > 0 { "debit" } else { "credit" }.to_owned())
    }

    fn has_children(&self, path: &str) -> bool {
        let prefix = format!("{path}:");
        self.sides.keys().any(|k| k.starts_with(&prefix))
    }
}

fn leaf(path: &str) -> &str {
    path.rsplit(':').next().unwrap_or(path)
}

// Where each line of the ledger sits, and what the reading set aside.
pub(super) struct Placed {
    pub(super) by_line: HashMap<usize, String>,
    pub(super) blank_amounts: usize,
    pub(super) empty_splits: usize,
}

impl Placed {
    pub(super) fn notes(&self, book: &mut Book) {
        if self.blank_amounts > 0 {
            book.notes.push(format!(
                "{} Inventory Adjust row(s) have no Amount (inventory quantity, no money): not read as lines",
                self.blank_amounts
            ));
        }
        if self.empty_splits > 0 {
            book.notes.push(format!(
                "{} line(s) have an empty Split: each is grouped into its transaction by date, type, number and name",
                self.empty_splits
            ));
        }
    }
}

impl Reader<'_> {
    // Each heading resolved to its full path, each line placed under it, and every Total for row checked.
    pub(super) fn place(&self, rows: &Rows, accounts: &AccountTypes) -> Result<Placed, Error> {
        let (dist_at, amount_at, split_at, kind_at) = (
            self.col(&["distribution account"]),
            self.col(self.d.amount),
            self.col(self.d.split),
            self.col(self.d.kind),
        );
        let mut open: Vec<String> = Vec::new();
        // Each open account's own rows and its rows with its sub-accounts', as written.
        let mut sums: HashMap<String, (i64, i64)> = HashMap::new();
        let mut placed = Placed {
            by_line: HashMap::new(),
            blank_amounts: 0,
            empty_splits: 0,
        };
        for (line, row) in rows {
            let line = *line;
            let first = cell(row, Some(0));
            let others = row.iter().skip(1).any(|c| !c.trim().is_empty());
            if first.is_empty() && !others {
                continue;
            }
            if !first.is_empty() && !others {
                if stamp(first) || first.eq_ignore_ascii_case("total") {
                    continue;
                }
                let path = heading_path(first, line, &open, accounts)?;
                match path.rsplit_once(':') {
                    Some((parent, _)) => {
                        let k = open.iter().rposition(|o| o == parent).map_or(0, |k| k + 1);
                        open.truncate(k);
                    }
                    None => open.clear(),
                }
                sums.entry(path.clone()).or_default();
                open.push(path);
                continue;
            }
            let lower = first.to_lowercase();
            if let Some(rest) = lower.strip_prefix("total for ") {
                self.total_for(line, row, rest, amount_at, &mut open, &sums, accounts)?;
                continue;
            }
            if lower == "total" {
                continue;
            }
            let Some(path) = open.last().cloned() else {
                return Err(at(line, "no account heading names this row's account"));
            };
            let dist = cell(row, dist_at);
            if dist != leaf(&path) {
                return Err(at(
                    line,
                    &format!(
                        "the Distribution account {} is not the account its heading names ({})",
                        crate::mask(dist),
                        crate::mask(&path)
                    ),
                ));
            }
            if cell(row, amount_at).is_empty() {
                let kind = cell(row, kind_at);
                if !BLANK_AMOUNT_TYPES.contains(&kind) {
                    return Err(at(
                        line,
                        &format!(
                            "this {} row has a blank Amount; Quarter reads a blank Amount only on an Inventory Adjust \
                             row, never as 0",
                            crate::mask(if kind.is_empty() { "untyped" } else { kind })
                        ),
                    ));
                }
                placed.blank_amounts += 1;
                continue;
            }
            let v = self.money(row, line)?;
            if cell(row, split_at).is_empty() {
                placed.empty_splits += 1;
            }
            for (i, p) in open.iter().enumerate() {
                let s = sums.entry(p.clone()).or_default();
                s.1 = s.1.saturating_add(v);
                if i + 1 == open.len() {
                    s.0 = s.0.saturating_add(v);
                }
            }
            placed.by_line.insert(line, path);
        }
        Ok(placed)
    }

    // A Total for row: equal to its account's own rows, or with sub-accounts to all of them.
    #[allow(clippy::too_many_arguments)]
    fn total_for(
        &self,
        line: usize,
        row: &[String],
        rest: &str,
        amount_at: Option<usize>,
        open: &mut Vec<String>,
        sums: &HashMap<String, (i64, i64)>,
        accounts: &AccountTypes,
    ) -> Result<(), Error> {
        let (name, whole) = match rest.strip_suffix(" with sub-accounts") {
            Some(n) => (n, true),
            None => (rest, false),
        };
        let Some(k) = open
            .iter()
            .rposition(|p| leaf(p).eq_ignore_ascii_case(name))
        else {
            return Err(at(
                line,
                "the Total for row closes no account heading above it",
            ));
        };
        let path = open[k].clone();
        let (own, all) = sums.get(&path).copied().unwrap_or_default();
        let want = if whole { all } else { own };
        let places = places(&self.currency);
        let text = cell(row, amount_at);
        let stated = if text.is_empty() {
            0
        } else {
            amount(text, Some(','), '.', places)
                .ok_or_else(|| at(line, "the total is not an amount Quarter can read"))?
        };
        if stated != want {
            let shown = |m: i64| {
                let t = major(u128::from(m.unsigned_abs()), places);
                if m < 0 { format!("-{t}") } else { t }
            };
            return Err(at(
                line,
                &format!(
                    "the Total for {} row says {}, but its rows add up to {}",
                    crate::mask(&path),
                    shown(stated),
                    shown(want)
                ),
            ));
        }
        // A parent stays open for its sub-accounts until its with-sub-accounts total; any other account closes.
        if whole || !accounts.has_children(&path) {
            open.truncate(k);
        }
        Ok(())
    }

    // An Account List's TOTAL row, when it has one: the Total balance column's sum, so the two never silently differ.
    pub(super) fn list_total(&self, all: &Rows, accounts: &[super::Account]) -> Result<(), Error> {
        let Some(col) = self.col(&["total balance", "balance total"]) else {
            return Ok(());
        };
        let name_at = self.col(self.d.list_name);
        let lines: Vec<usize> = accounts.iter().map(|a| a.line).collect();
        let Some((line, row)) = all.iter().find(|(_, r)| {
            cell(r, name_at).eq_ignore_ascii_case("total") && !cell(r, Some(col)).is_empty()
        }) else {
            return Ok(());
        };
        let places = places(&self.currency);
        let read = |text: &str, n: usize| -> Result<i64, Error> {
            if text.is_empty() {
                return Ok(0);
            }
            amount(text, Some(','), '.', places)
                .ok_or_else(|| at(n, "a Total balance is not an amount Quarter can read"))
        };
        let mut want = 0_i64;
        for (n, r) in all.iter().filter(|(n, _)| lines.contains(n)) {
            want = want.saturating_add(read(cell(r, Some(col)), *n)?);
        }
        let stated = read(cell(row, Some(col)), *line)?;
        if stated != want {
            return Err(at(
                *line,
                &format!(
                    "the Account List's TOTAL says {}, but its accounts' Total balances add up to {}",
                    major(u128::from(stated.unsigned_abs()), places),
                    major(u128::from(want.unsigned_abs()), places)
                ),
            ));
        }
        Ok(())
    }
}

// A heading's full path: the Account List account with this last name whose parent is the deepest heading still
// open, else the one top-level account with this name.
fn heading_path(
    name: &str,
    line: usize,
    open: &[String],
    accounts: &AccountTypes,
) -> Result<String, Error> {
    let candidates: Vec<&String> = accounts.sides.keys().filter(|p| leaf(p) == name).collect();
    let under = candidates
        .iter()
        .filter_map(|p| {
            let (parent, _) = p.rsplit_once(':')?;
            open.iter().rposition(|o| o == parent).map(|k| (k, *p))
        })
        .max_by_key(|(k, _)| *k)
        .map(|(_, p)| p.clone());
    if let Some(p) = under {
        return Ok(p);
    }
    match candidates
        .iter()
        .filter(|p| !p.contains(':'))
        .collect::<Vec<_>>()
        .as_slice()
    {
        [p] => Ok((**p).clone()),
        _ => Err(at(
            line,
            &format!(
                "the heading {} is no single account in the Account List under the headings above it; give the \
                 Account List exported with this ledger",
                crate::mask(name)
            ),
        )),
    }
}
