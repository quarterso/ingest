// SPDX-License-Identifier: Apache-2.0
// A file read into records of the one record shape, each citing the line it came from.
use readers::check::Kind;
use readers::csv::{self, Columns};
use readers::files::{self, processor, seller};
use readers::{Error, Fingerprints, books};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::borrow::Cow;
use time::Date;

// The bank CSV read with every column found from its header, as `check` reads it.
const COLUMNS: Columns<'static> = Columns {
    date: None,
    description: None,
    amount: None,
    credit: None,
    debit: None,
    id: None,
    balance: None,
    currency_column: None,
    date_format: csv::DATE_FORMAT,
    date_format_given: false,
    thousands: Some(csv::THOUSANDS),
    decimal: csv::DECIMAL,
    currency: csv::CURRENCY,
    source: "file",
    positive_is_money_in: false,
    charges: None,
    identity: None,
    held: None,
    headerless: false,
};

// The kind given, or the first kind that reads the whole file, in the order `check` tries them.
pub fn kind_of(bytes: &[u8], given: Option<Kind>, today: Date) -> Result<Kind, String> {
    if let Some(kind) = given {
        return Ok(kind);
    }
    if let Some(kind) = Kind::ALL.into_iter().find(|k| k.read(bytes, today).is_ok()) {
        return Ok(kind);
    }
    // No reader read the file whole. When reading it as a bank CSV fails on the dates (an ambiguous month-first vs
    // day-first column, or a column no format reads), that reason names the column, a line and the --date-format
    // fix, which is far more useful than a generic miss, so surface it instead.
    if let Err(Error::Csv(why)) = csv::read(bytes, &COLUMNS)
        && why.contains("--date-format")
    {
        return Err(format!("read as a bank CSV, this file is refused: {why}"));
    }
    // A books report that names its own row is refused with that reason, not a generic miss.
    if books::names_a_report(bytes)
        && let Err(why) = books::read(bytes, csv::CURRENCY)
    {
        return Err(format!(
            "read as a books report, this file is refused: {why}"
        ));
    }
    Err("no reader reads this file whole; run `quarter-ingest check` to see every problem".into())
}

// What a person says about a bank CSV: the format of its dates and the columns to read, each left out to let the
// reader find it. Any of them reads the file as a bank CSV.
#[derive(clap::Args, Default, Clone)]
pub struct CsvArgs {
    /// Read a bank CSV's dates in this format, such as %m/%d/%Y. Without it, a date column that is not
    /// year-month-day may decide its own format when every way of reading it gives the same days, and each
    /// line then names the format beside its record
    #[arg(long)]
    pub date_format: Option<String>,
    /// A bank CSV's date column, by its header
    #[arg(long, value_name = "COLUMN")]
    pub date: Option<String>,
    /// A bank CSV's description column, by its header
    #[arg(long, value_name = "COLUMN")]
    pub description: Option<String>,
    /// A bank CSV's signed amount column, by its header
    #[arg(long, value_name = "COLUMN")]
    pub amount: Option<String>,
    /// A bank CSV's money-in column, by its header (with --debit)
    #[arg(long, value_name = "COLUMN")]
    pub credit: Option<String>,
    /// A bank CSV's money-out column, by its header (with --credit)
    #[arg(long, value_name = "COLUMN")]
    pub debit: Option<String>,
    /// A bank CSV's running balance column, by its header
    #[arg(long, value_name = "COLUMN")]
    pub balance: Option<String>,
    /// A bank CSV's line id column, by its header
    #[arg(long, value_name = "COLUMN")]
    pub id: Option<String>,
    /// A bank CSV's currency column, by its header
    #[arg(long, value_name = "COLUMN")]
    pub currency_column: Option<String>,
    /// A bank CSV's currency where no column names one, a 3-letter ISO 4217 code [default: USD]
    #[arg(long, value_name = "CODE")]
    pub currency: Option<String>,
    /// The last day a bank CSV covers, YYYY-MM-DD: a CSV states no period, so without it the coverage is its first
    /// and last line's days
    #[arg(long, value_name = "DATE")]
    pub through: Option<String>,
    /// Read a single amount column so a positive amount is a charge, money out (for a card export that writes
    /// charges positive and carries no debit/credit or Type column)
    #[arg(long, conflicts_with = "charges_negative")]
    pub charges_positive: bool,
    /// Read a single amount column so a positive amount is money in, as written
    #[arg(long)]
    pub charges_negative: bool,
}

impl CsvArgs {
    // Whether any option but --currency is given: --currency alone may be a books file's currency.
    pub fn given_besides_currency(&self) -> bool {
        let mut rest = self.clone();
        rest.currency = None;
        rest.given()
    }

    pub fn given(&self) -> bool {
        [
            &self.date_format,
            &self.date,
            &self.description,
            &self.amount,
            &self.credit,
            &self.debit,
            &self.balance,
            &self.id,
            &self.currency_column,
            &self.currency,
            &self.through,
        ]
        .iter()
        .any(|v| v.is_some())
            || self.charges_positive
            || self.charges_negative
    }
}

// A file's records, each with its line, and the statements a bank file holds: each account with its currency and
// closing balance (null when the file gives none), an account with no activity included.
pub struct Read {
    pub lines: Vec<Value>,
    pub statements: Vec<Value>,
    // What the whole read says beside its records, printed on the contract line: for a Xero Account Transactions
    // report, how many lines are paired into entries and how many are single. Null for every other kind.
    pub summary: Value,
}

// What a read says beside its records: a bank file's statements, and the summary (a Xero ledger's format, accounts,
// one_sided and merged; how entries were paired; how the currency was read; a bank CSV's coverage). The CLI prints it
// after the contract on its head line and MCP read_file returns it masked as "head": one function, so they cannot drift.
pub fn head(got: &Read) -> Value {
    let mut head = json!({});
    if !got.statements.is_empty() {
        head["statements"] = got.statements.clone().into();
    }
    if let Some(summary) = got.summary.as_object() {
        for (k, v) in summary {
            head[k] = v.clone();
        }
    }
    head
}

// Each record with its line; a ledger line cites the first row of its entry that posts to its account.
pub fn records(kind: Kind, bytes: &[u8], today: Date, key: &[u8; 32]) -> Result<Vec<Value>, Error> {
    read_file(kind, bytes, today, key, &CsvArgs::default()).map(|r| r.lines)
}

// As `records`, with the statements and a bank CSV read as the person said. What the record shape has no place for
// rides beside it in the line: a deduced date format ("date_format"), a CSV line's running balance ("balance_minor"),
// and a currency only BAI2's default gives ("currency").
// The event reader kinds carry no statements and keep no bank-file balances, so each line is just its record.
fn rows_only(lines: Vec<readers::csv::Line>) -> Read {
    Read {
        lines: lines
            .into_iter()
            .map(|l| json!({"line": l.at, "record": l.record}))
            .collect(),
        statements: Vec::new(),
        summary: Value::Null,
    }
}

// A bank CSV read with the columns and direction the caller named, each line carrying its deduced date format and
// running balance where the file gives them.
fn read_bank_csv(bytes: &[u8], given: &CsvArgs) -> Result<Read, Error> {
    let currency = given.currency.as_deref().map(str::to_ascii_uppercase);
    let columns = Columns {
        date: given.date.as_deref(),
        description: given.description.as_deref(),
        amount: given.amount.as_deref(),
        credit: given.credit.as_deref(),
        debit: given.debit.as_deref(),
        id: given.id.as_deref(),
        balance: given.balance.as_deref(),
        currency_column: given.currency_column.as_deref(),
        date_format: given.date_format.as_deref().unwrap_or(csv::DATE_FORMAT),
        date_format_given: given.date_format.is_some(),
        currency: currency.as_deref().unwrap_or(csv::CURRENCY),
        charges: if given.charges_positive {
            Some(true)
        } else if given.charges_negative {
            Some(false)
        } else {
            None
        },
        ..COLUMNS
    };
    let s = csv::read(bytes, &columns)?;
    let coverage = csv_coverage(&s.lines, given.through.as_deref())?;
    let balances: std::collections::HashMap<usize, i64> = s.balances.iter().copied().collect();
    let read_as = s.date_format;
    let lines = s
        .lines
        .into_iter()
        .map(|l| {
            let mut v = json!({"line": l.at, "record": l.record});
            if let Some(f) = &read_as {
                v["date_format"] = f.clone().into();
            }
            if let Some(b) = balances.get(&l.at) {
                v["balance_minor"] = (*b).into();
            }
            v
        })
        .collect();
    Ok(Read {
        lines,
        statements: Vec::new(),
        summary: json!({"coverage": coverage}),
    })
}

// A bank file's statement on the contract line: its account, currency, opening balance (null for OFX) and closing balance, and the days it covers as
// the file states them (null when it states none).
fn statement(a: &files::Account) -> Value {
    let coverage = a.coverage.map_or(Value::Null, |c| {
        json!({"from": c.from.to_string(), "through": c.through.to_string(), "source": c.source})
    });
    json!({"account": a.account, "currency": a.currency, "opening_minor": a.opening_minor, "closing_minor": a.closing_minor,
        "coverage": coverage})
}

// A bank CSV states no period. Its coverage is the first and last line's days, said to be from the lines; with
// --through the person states the last day it covers, which may not be before its last line.
fn csv_coverage(lines: &[csv::Line], through: Option<&str>) -> Result<Value, Error> {
    let days: Vec<&str> = lines
        .iter()
        .filter_map(|l| l.record["occurred_at"].as_str())
        .map(|d| d.get(..10).unwrap_or(d))
        .collect();
    let (Some(first), Some(last)) = (days.iter().min(), days.iter().max()) else {
        return Ok(Value::Null);
    };
    let Some(through) = through else {
        return Ok(json!({"from": first, "through": last, "source": "from the lines"}));
    };
    let stated = time::Date::parse(
        through,
        time::macros::format_description!("[year]-[month]-[day]"),
    )
    .map_err(|_| Error::Csv("--through must be a day written YYYY-MM-DD".into()))?;
    if stated.to_string().as_str() < *last {
        return Err(Error::Csv(format!(
            "--through {stated} is before the statement's last line, on {last}"
        )));
    }
    Ok(json!({"from": first, "through": stated.to_string(), "source": "first line to --through"}))
}

pub fn read_file(
    kind: Kind,
    bytes: &[u8],
    today: Date,
    key: &[u8; 32],
    given: &CsvArgs,
) -> Result<Read, Error> {
    let lines = match kind {
        Kind::BankFile => {
            let f = files::read(bytes, &Fingerprints::new(key))?;
            let defaulted = f.defaulted_currency;
            let statements = f.accounts.iter().map(statement).collect();
            let lines = f
                .lines
                .into_iter()
                .map(|l| {
                    let mut v = json!({"line": l.at, "record": l.record});
                    if defaulted.contains(&l.at) {
                        v["currency"] = files::BAI2_DEFAULT_CURRENCY.into();
                    }
                    v
                })
                .collect();
            return Ok(Read {
                lines,
                statements,
                summary: Value::Null,
            });
        }
        Kind::BankCsv => return read_bank_csv(bytes, given),
        Kind::Stripe => processor::read(bytes, today, &processor::Zone::named(None)?)?.lines,
        Kind::Export(export) => {
            seller::read(export, bytes, today, &processor::Zone::named(None)?)?.lines
        }
        Kind::Books => return Ok(book_lines(&books::read(bytes, csv::CURRENCY)?)),
        Kind::StripeEvents => return Ok(rows_only(readers::events::events(bytes)?)),
        Kind::EventsLog => return Ok(rows_only(readers::events::log(bytes)?)),
        Kind::Vendors => {
            return Err(Error::File {
                format: "vendor list",
                why: "a vendor list holds bank details, so `read` does not print it; `check` reads it".into(),
            });
        }
    };
    Ok(Read {
        lines: lines
            .into_iter()
            .map(|l| json!({"line": l.at, "record": l.record}))
            .collect(),
        statements: Vec::new(),
        summary: Value::Null,
    })
}

// A books file's records: one line per account, aging row or ledger line, as its report gives them.
fn book_lines(book: &books::Book) -> Read {
    // A trial balance gives one line per account: debits positive, credits negative, as ledger lines are.
    let payable = book.report == books::Report::ApAgingSummary;
    let lines = if let (books::Report::ArAgingSummary | books::Report::ApAgingSummary, Some(day)) =
        (book.report, book.as_of)
    {
        // A payables aging is its own record type, so a receivables check is never handed one.
        let (kind, who) = if payable {
            ("payable_aging_line", "vendor")
        } else {
            ("aging_line", "customer")
        };
        // One line per customer row; the report's total rows were checked against them and are not lines.
        book.aging
            .iter()
            .map(|a| {
                let buckets: Vec<Value> = a
                    .buckets
                    .iter()
                    .map(|(label, v)| json!({"label": label, "amount_minor": v}))
                    .collect();
                let mut record = json!({"type": kind, "parent": a.parent, "buckets": buckets,
                    "total_minor": a.total_minor, "as_of": day.to_string(), "currency": book.currency});
                record[who] = a.customer.clone().into();
                json!({"line": a.line, "record": record})
            })
            .collect()
    } else if let (books::Report::TrialBalance, Some(day)) = (book.report, book.as_of) {
        book.accounts
            .iter()
            .map(|a| {
                let balance = a.balance_minor.unwrap_or(0);
                let side = if balance < 0 { "credit" } else { "debit" };
                // Every line carries what the whole report says, so a tie-out can report it: debits less
                // credits (0 when they agree), and any note on how it was read.
                json!({"line": a.line, "record": {"type": "trial_balance_line", "account": a.name,
                    "balance_minor": balance, "side": side, "as_of": day.to_string(),
                    "currency": book.currency, "out_of_balance_minor": book.out_of_balance_minor,
                    "notes": book.notes}})
            })
            .collect()
    } else {
        ledger(book)
    };
    let mut summary = basis_counts(book);
    if let Some(head) = book.xero.as_ref().and_then(Value::as_object) {
        if summary.is_null() {
            summary = json!({});
        }
        for (k, v) in head {
            summary[k] = v.clone();
        }
    }
    if let Some(note) = &book.currency_note {
        if summary.is_null() {
            summary = json!({});
        }
        summary["currency"] = note.clone().into();
    }
    Read {
        lines,
        statements: Vec::new(),
        summary,
    }
}

// A books file read in the currency the caller stated (--currency).
pub fn read_books_in(bytes: &[u8], currency: &str) -> Result<Read, Error> {
    Ok(book_lines(&books::read_in(bytes, currency)?))
}

// A QuickBooks general ledger read with its Account List (--accounts): its ledger lines, in each account's side.
pub fn read_books_with(bytes: &[u8], accounts: &books::AccountTypes) -> Result<Read, Error> {
    let book = books::read_with_accounts(bytes, csv::CURRENCY, accounts)?;
    Ok(Read {
        lines: ledger(&book),
        statements: Vec::new(),
        summary: Value::Null,
    })
}

// A ledger's lines, and the opening balances an Account Transactions report states (never ledger lines), in row
// order. A line whose entry the reader had to work out says how: entry_basis "paired" or "single".
fn ledger(book: &books::Book) -> Vec<Value> {
    let mut out: Vec<Value> = book
        .postings
        .iter()
        .map(|p| {
            let mut record = json!({"type": "ledger_line", "entry": p.entry, "day": p.day.to_string(),
                "account": p.account, "amount_minor": p.amount_minor, "currency": book.currency, "party": p.party,
                "transaction_type": p.kind});
            if let Some(basis) = p.basis {
                record["entry_basis"] = basis.into();
            }
            json!({"line": p.line, "record": record})
        })
        .collect();
    if let Some(day) = book.opening_as_of {
        out.extend(book.openings.iter().map(|o| {
            json!({"line": o.line, "record": {"type": "opening_balance_line", "account": o.account,
                "balance_minor": o.balance_minor, "as_of": day.to_string(), "currency": book.currency}})
        }));
        out.sort_by_key(|v| v["line"].as_u64());
    }
    out
}

// How many lines are paired into entries and how many single, when the reader had to work entries out.
pub fn basis_counts(book: &books::Book) -> Value {
    let count = |b: &str| book.postings.iter().filter(|p| p.basis == Some(b)).count();
    if book.postings.iter().all(|p| p.basis.is_none()) {
        return Value::Null;
    }
    json!({"entries": {"paired": count("paired"), "single": count("single")}})
}

// Every string masked as Quarter masks text a model sees: `schema::mask` first (long digit runs and card numbers),
// then email addresses. This is the display path only (`read --mask` and every MCP read); it never touches receipts
// or record bytes. Names are not masked.
pub fn masked(v: &mut Value) {
    match v {
        Value::String(s) => {
            if let Cow::Owned(m) = schema::mask(s) {
                *s = m;
            }
            if let Cow::Owned(m) = mask_emails(s) {
                *s = m;
            }
        }
        Value::Array(items) => items.iter_mut().for_each(masked),
        Value::Object(map) => map.values_mut().for_each(masked),
        _ => {}
    }
}

// Mask email addresses, keeping the local part's first character and the whole domain: `jane.doe@example.com`
// becomes `j***@example.com`. An email is a local part of `[A-Za-z0-9._%+-]+`, an `@`, and a domain of
// dot-separated `[A-Za-z0-9-]+` labels with a dot between two non-empty labels and a last label of at least two
// ASCII letters. `@handle`, `a@b` (no dot), `10@12.50` (numeric last label), amounts and dates are left
// alone, and a second pass changes nothing, because `j***@` has no local part before the `@`. The scanner only ever
// cuts on these ASCII bytes, so it never splits a multi-byte character.
fn mask_emails(text: &str) -> Cow<'_, str> {
    let bytes = text.as_bytes();
    let is_local =
        |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'%' | b'+' | b'-');
    let is_label = |b: u8| b.is_ascii_alphanumeric() || b == b'-';
    // From `start`, the end of a domain of `is_label` labels joined by single dots. A domain needs a dot between two
    // non-empty labels and a last label of at least two ASCII letters, so a numeric last label (`12.50`) and a
    // trailing dot (`example.`) are not domains. A sentence period after a real domain is excluded from `end`.
    let domain_end = |start: usize| {
        let (mut i, mut end) = (start, start);
        let (mut between_dot, mut last_start, mut last_end) = (false, start, start);
        loop {
            let label = i;
            while i < bytes.len() && is_label(bytes[i]) {
                i += 1;
            }
            if i == label {
                break;
            }
            if end > start {
                between_dot = true;
            }
            (last_start, last_end, end) = (label, i, i);
            if bytes.get(i) == Some(&b'.') {
                i += 1;
            } else {
                break;
            }
        }
        let last_label_is_tld = last_end - last_start >= 2
            && bytes[last_start..last_end]
                .iter()
                .all(u8::is_ascii_alphabetic);
        (between_dot && last_label_is_tld).then_some(end)
    };
    let mut out: Option<String> = None;
    let (mut i, mut local_start, mut flushed) = (0, 0, 0);
    while i < bytes.len() {
        let b = bytes[i];
        if is_local(b) {
            if i == 0 || !is_local(bytes[i - 1]) {
                local_start = i;
            }
            i += 1;
            continue;
        }
        if b == b'@'
            && i > local_start
            && is_local(bytes[i - 1])
            && let Some(end) = domain_end(i + 1)
        {
            let out = out.get_or_insert_with(|| String::with_capacity(text.len()));
            out.push_str(&text[flushed..local_start]);
            out.push(bytes[local_start] as char);
            out.push_str("***@");
            out.push_str(&text[i + 1..end]);
            (flushed, i, local_start) = (end, end, end);
            continue;
        }
        i += 1;
    }
    match out {
        Some(mut out) => {
            out.push_str(&text[flushed..]);
            Cow::Owned(out)
        }
        None => Cow::Borrowed(text),
    }
}

// The references a bank file gave that no record keeps, each with its line, kind and why (never the value).
pub fn dropped(kind: Kind, bytes: &[u8]) -> Vec<Value> {
    if kind != Kind::BankFile {
        return Vec::new();
    }
    files::read(bytes, &Fingerprints::new(&[0; 32])).map_or_else(|_| Vec::new(), |f| f.dropped)
}

// `check`'s answer, with each command named as this tool runs it, and any reference a bank file gave that no
// record could keep.
pub fn checked(bytes: &[u8], given: Option<Kind>, today: Date) -> Value {
    let mut out = readers::check::file(bytes, given, today);
    if let Ok(Kind::BankFile) = kind_of(bytes, given, today) {
        out["dropped_references"] = dropped(Kind::BankFile, bytes).into();
    }
    let ours = |v: &mut Value| {
        if let Some(kind) = v["kind"].as_str().map(str::to_owned) {
            v["command"] = format!("quarter-ingest read --as {kind}").into();
        }
    };
    for r in out["reads_as"].as_array_mut().into_iter().flatten() {
        ours(r);
    }
    if out.get("closest").is_some() {
        ours(&mut out["closest"]);
    }
    out
}

// The record contract `read --schema-version` prints first: the line shape's name, this tool's version, the
// schema's version and a SHA-256 of its JSON Schema. A caller refuses a contract it does not know, so a changed
// record shape fails loudly instead of being read wrong.
pub const CONTRACT: &str = "quarter-files-read/1";

pub fn contract() -> Value {
    let schema = serde_json::to_string(&schema::json_schema()).unwrap_or_default();
    json!({"contract": CONTRACT, "tool_version": env!("CARGO_PKG_VERSION"), "schema_version": schema::VERSION,
        "schema_sha256": hex::encode(Sha256::digest(schema.as_bytes()))})
}

#[cfg(test)]
mod tests {
    use super::*;

    fn books(name: &str) -> Vec<Value> {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/books")
            .join(name);
        let bytes = crate::bytes_of(&path).unwrap();
        let today = time::macros::date!(2026 - 12 - 02);
        let kind = kind_of(&bytes, None, today).unwrap();
        let first = records(kind, &bytes, today, &[0; 32]).unwrap();
        assert_eq!(
            first,
            records(kind, &bytes, today, &[0; 32]).unwrap(),
            "{name} reads the same twice"
        );
        first
    }

    // The currency rule: a books file that names no currency reads as USD and says so; one that names another
    // currency is refused unless --currency says it. The CAD ledger carries a Currency column on each line, the form
    // QuickBooks Online adds to a multicurrency company's ledger (from its report options, not a real export).
    const CAD_LEDGER: &str = "Ferncliff Pottery\nGeneral Ledger\nNovember 2025\n\n\
        ,Date,Transaction Type,Num,Name,Memo/Description,Split,Currency,Amount,Balance\n\
        Harbor Checking,,,,,,,,,\n,11/02/2025,Expense,,Harbor Lane,,Rent,CAD,-450.00,-450.00\n\
        Total for Harbor Checking,,,,,,,,-$450.00,\nRent,,,,,,,,,\n\
        ,11/02/2025,Expense,,Harbor Lane,,Harbor Checking,CAD,450.00,450.00\nTotal for Rent,,,,,,,,$450.00,\n";

    #[test]
    fn a_books_file_names_its_currency_or_says_it_was_read_as_usd() {
        let today = time::macros::date!(2026 - 12 - 02);
        let usd = std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../fixtures/books/quickbooks-trial-balance.csv"),
        )
        .unwrap();
        let out = checked(&usd, None, today);
        assert_eq!(
            out["currency"],
            "amounts read as USD (the file names no currency)"
        );
        let read = read_file(Kind::Books, &usd, today, &[0; 32], &CsvArgs::default()).unwrap();
        assert_eq!(
            read.summary["currency"],
            "amounts read as USD (the file names no currency)"
        );
        // Stated with --currency, nothing is said.
        let stated = readers::check::books_in(&usd, "USD");
        assert!(stated.get("currency").is_none());

        let cad = CAD_LEDGER.as_bytes().to_vec();
        let refused = readers::books::read(&cad, csv::CURRENCY)
            .err()
            .unwrap()
            .to_string();
        assert!(
            refused.contains("the file names its currency as CAD, and Quarter reads books as USD unless told; read it with --currency CAD"),
            "{refused}"
        );
        let out = checked(&cad, Some(Kind::Books), today);
        assert!(
            out["problems"][0]["why"]
                .as_str()
                .unwrap()
                .contains("--currency CAD")
        );
        let got = read_books_in(&cad, "CAD").unwrap();
        assert_eq!(got.lines.len(), 2);
        assert!(got.lines.iter().all(|v| v["record"]["currency"] == "CAD"));
        assert!(got.summary.get("currency").is_none());
        let wrong = readers::books::read_in(&cad, "EUR")
            .err()
            .unwrap()
            .to_string();
        assert!(
            wrong.contains("the file names its currency as CAD, but --currency says EUR"),
            "{wrong}"
        );
        // Two currencies in one file are refused: each is its own books.
        let mixed = CAD_LEDGER.replacen(",CAD,450.00", ",USD,450.00", 1);
        let why = readers::books::read_in(mixed.as_bytes(), "CAD")
            .err()
            .unwrap()
            .to_string();
        assert!(
            why.contains("names more than one currency (CAD, USD)"),
            "{why}"
        );
    }

    #[test]
    fn a_statement_says_the_days_it_covers_and_a_csv_its_first_and_last_line() {
        let today = time::macros::date!(2026 - 12 - 02);
        let ofx = std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../fixtures/bankfiles/operating.ofx"),
        )
        .unwrap();
        let got = read_file(Kind::BankFile, &ofx, today, &[7; 32], &CsvArgs::default()).unwrap();
        assert_eq!(
            got.statements[0]["coverage"],
            json!({"from": "2026-09-17", "through": "2026-09-21", "source": "OFX DTSTART and DTEND"})
        );
        let csv = b"Date,Description,Amount\n2026-11-02,COFFEE,-4.00\n2026-11-05,TRANSFER,100.00\n";
        let lines = read_file(Kind::BankCsv, csv, today, &[0; 32], &CsvArgs::default()).unwrap();
        assert_eq!(
            lines.summary["coverage"],
            json!({"from": "2026-11-02", "through": "2026-11-05", "source": "from the lines"})
        );
        let through = CsvArgs {
            through: Some("2026-11-30".into()),
            ..CsvArgs::default()
        };
        let stated = read_file(Kind::BankCsv, csv, today, &[0; 32], &through).unwrap();
        assert_eq!(
            stated.summary["coverage"],
            json!({"from": "2026-11-02", "through": "2026-11-30", "source": "first line to --through"})
        );
        let early = CsvArgs {
            through: Some("2026-11-04".into()),
            ..CsvArgs::default()
        };
        let why = read_file(Kind::BankCsv, csv, today, &[0; 32], &early)
            .err()
            .unwrap()
            .to_string();
        assert!(
            why.contains("--through 2026-11-04 is before the statement's last line, on 2026-11-05"),
            "{why}"
        );
    }

    #[test]
    fn check_says_a_trial_balance_is_out_of_balance_or_has_no_total_row() {
        let today = time::macros::date!(2026 - 12 - 02);
        let unbalanced =
            b"Trial Balance\n\"As of October 31, 2026\"\n\n,Debit,Credit\nChecking,10.00,\n\
            Sales,,9.00\nTOTAL,10.00,9.00\n";
        let out = checked(unbalanced, None, today);
        assert_eq!(out["reads_as"][0]["kind"], "books");
        assert_eq!(
            out["problems"],
            json!([{"why": "debits exceed credits by 1.00 USD", "count": 1, "lines": []}])
        );
        assert!(out.get("notes").is_none());
        let lines = records(Kind::Books, unbalanced, today, &[0; 32]).unwrap();
        assert_eq!(lines[0]["record"]["out_of_balance_minor"], 100);
        let untotalled = b"Trial Balance\n\"As of October 31, 2026\"\n\n,Debit,Credit\nChecking,10.00,\nSales,,10.00\n";
        let out = checked(untotalled, None, today);
        assert_eq!(out["notes"], json!(["no total row; totals checked by sum"]));
        assert_eq!(out["problems"], json!([]));
        let lines = records(Kind::Books, untotalled, today, &[0; 32]).unwrap();
        assert_eq!(
            lines[1]["record"]["notes"],
            json!(["no total row; totals checked by sum"])
        );
    }

    #[test]
    fn a_trial_balance_reads_one_line_per_account_citing_its_row() {
        let got = books("quickbooks-trial-balance.csv");
        assert_eq!(got.len(), 9);
        assert_eq!(
            got[0],
            json!({"line": 6, "record": {"type": "trial_balance_line", "account": "Mercury Checking",
                "balance_minor": 19_596_058, "side": "debit", "as_of": "2026-10-31", "currency": "USD",
                "out_of_balance_minor": 0, "notes": []}})
        );
        assert_eq!(
            got[2],
            json!({"line": 8, "record": {"type": "trial_balance_line", "account": "Stripe Clearing",
                "balance_minor": -25_000, "side": "credit", "as_of": "2026-10-31", "currency": "USD",
                "out_of_balance_minor": 0, "notes": []}})
        );
        let net: i64 = got
            .iter()
            .map(|v| v["record"]["balance_minor"].as_i64().unwrap())
            .sum();
        assert_eq!(net, 0);

        let xero = books("xero-trial-balance.csv");
        let sales = &xero[0];
        assert_eq!(
            (
                sales["line"].as_u64(),
                sales["record"]["balance_minor"].as_i64()
            ),
            (Some(7), Some(-28_257_000))
        );
        assert_eq!(
            (&sales["record"]["side"], &sales["record"]["as_of"]),
            (&json!("credit"), &json!("2026-10-31"))
        );
    }

    #[test]
    fn a_quickbooks_ledger_reads_and_checks_with_its_account_list() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/books");
        let gl = crate::bytes_of(&dir.join("quickbooks-general-ledger-distribution.csv")).unwrap();
        let list = crate::bytes_of(&dir.join("quickbooks-account-list-types.csv")).unwrap();
        let types = readers::books::AccountTypes::read(&list, csv::CURRENCY).unwrap();
        let got = read_books_with(&gl, &types).unwrap();
        let bill = got
            .lines
            .iter()
            .find(|v| v["record"]["account"] == "Supplies:Plants and Soil")
            .unwrap();
        assert_eq!(bill["line"], 40);
        assert_eq!(bill["record"]["amount_minor"], 12_000);
        assert_eq!(bill["record"]["type"], "ledger_line");
        let out = readers::check::books_with_accounts(&gl, &types);
        assert_eq!(out["reads_as"][0]["kind"], "books");
        assert_eq!(out["problems"], json!([]));
        assert_eq!(out["notes"].as_array().map(Vec::len), Some(2));
        // Without the list, check says which export the ledger needs.
        let plain = checked(&gl, Some(Kind::Books), time::macros::date!(2026 - 12 - 02));
        let why = plain["problems"][0]["why"].as_str().unwrap();
        assert!(why.contains("give it with --accounts FILE"), "{why}");
    }

    #[test]
    fn account_transactions_give_ledger_lines_with_their_basis_and_opening_balances() {
        let got = books("xero-account-transactions.xlsx");
        assert_eq!(got.len(), 15);
        assert_eq!(
            got[0],
            json!({"line": 8, "record": {"type": "opening_balance_line", "account": "Operating Account",
                "balance_minor": 500_000, "as_of": "2026-09-30", "currency": "USD"}})
        );
        assert_eq!(
            got[1],
            json!({"line": 9, "record": {"type": "ledger_line", "entry": "pair-9-38", "day": "2026-10-06",
                "account": "Operating Account", "amount_minor": -120_000, "currency": "USD",
                "party": "Harbor Lane Properties", "transaction_type": null, "entry_basis": "paired"}})
        );
        let basis = |b: &str| {
            got.iter()
                .filter(|v| v["record"]["entry_basis"] == b)
                .count()
        };
        assert_eq!((basis("paired"), basis("single")), (8, 4));
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/books/xero-account-transactions.xlsx");
        let bytes = crate::bytes_of(&path).unwrap();
        let today = time::macros::date!(2026 - 12 - 02);
        let read = read_file(Kind::Books, &bytes, today, &[0; 32], &CsvArgs::default()).unwrap();
        // The head also names the format and each account's stated and computed figures (see FORMATS.md).
        let mut summary = read.summary;
        assert_eq!(summary["format"], "xero-account-transactions");
        assert_eq!(summary["accounts"].as_array().map(Vec::len), Some(5));
        summary
            .as_object_mut()
            .unwrap()
            .retain(|k, _| k != "format" && k != "accounts");
        assert_eq!(
            summary,
            json!({"entries": {"paired": 8, "single": 4},
                "currency": "amounts read as USD (the file names no currency)"})
        );
        let out = checked(&bytes, None, today);
        assert_eq!(out["reads_as"][0]["records"], 15);
        assert_eq!(out["entries"], json!({"paired": 8, "single": 4}));
        assert_eq!(
            out["notes"][0],
            "entries are paired from Related account, not from a transaction id: 8 rows paired, 4 single"
        );
        // Every other ledger names no basis.
        let gl = books("quickbooks-general-ledger.csv");
        assert!(gl.iter().all(|v| v["record"].get("entry_basis").is_none()));
    }

    #[test]
    fn a_payables_aging_reads_as_its_own_record_type_naming_the_vendor() {
        let got = books("quickbooks-ap-aging-summary.csv");
        assert_eq!(got.len(), 6);
        assert_eq!(
            got[5],
            json!({"line": 11, "record": {"type": "payable_aging_line", "vendor": "Glen Paper Co.",
                "parent": null,
                "buckets": [{"label": "CURRENT", "amount_minor": -2_500}, {"label": "1 - 30", "amount_minor": 0},
                    {"label": "31 - 60", "amount_minor": 0}, {"label": "61 - 90", "amount_minor": 0},
                    {"label": "91 AND OVER", "amount_minor": 0}],
                "total_minor": -2_500, "as_of": "2026-12-06", "currency": "USD"}})
        );
        let xero = books("xero-ap-aging-summary.xlsx");
        assert_eq!(xero.len(), 7);
        assert!(
            xero.iter()
                .all(|v| v["record"]["type"] == "payable_aging_line")
        );
        assert!(xero.iter().all(|v| v["record"].get("customer").is_none()));
    }

    #[test]
    fn a_real_aging_summary_reads_one_line_per_customer_citing_its_row() {
        let got = books("quickbooks-ar-aging-summary.csv");
        assert_eq!(got.len(), 17);
        assert_eq!(
            got[2],
            json!({"line": 9, "record": {"type": "aging_line", "customer": "12 Harbor Street",
                "parent": "Cedar Sports",
                "buckets": [{"label": "CURRENT", "amount_minor": 125_000}, {"label": "1 - 30", "amount_minor": 0},
                    {"label": "31 - 60", "amount_minor": 0}, {"label": "61 - 90", "amount_minor": 0},
                    {"label": "91 AND OVER", "amount_minor": 0}],
                "total_minor": 125_000, "as_of": "2026-12-06", "currency": "USD"}})
        );
        assert_eq!(got[0]["record"]["parent"], Value::Null);
        // A workbook's record cites the Excel row.
        let xero = books("xero-ar-aging-summary.xlsx");
        assert_eq!(xero.len(), 6);
        assert_eq!(
            xero[5],
            json!({"line": 12, "record": {"type": "aging_line", "customer": "Willow College",
                "parent": null,
                "buckets": [{"label": "1 - 30 Days", "amount_minor": 0},
                    {"label": "31 - 60 Days", "amount_minor": 512_000},
                    {"label": "61 - 90 Days", "amount_minor": 0}, {"label": "Older", "amount_minor": 0}],
                "total_minor": 512_000, "as_of": "2026-12-31", "currency": "USD"}})
        );
        let total: i64 = xero
            .iter()
            .map(|v| v["record"]["total_minor"].as_i64().unwrap())
            .sum();
        assert_eq!(total, 788_980);
    }

    #[test]
    fn every_ledger_line_cites_the_first_row_posting_to_its_account() {
        for name in [
            "quickbooks-general-ledger.csv",
            "xero-general-ledger.csv",
            "quickbooks-journal.csv",
        ] {
            let got = books(name);
            assert!(!got.is_empty(), "{name}");
            for v in &got {
                assert_eq!(v["record"]["type"], "ledger_line", "{name}");
                assert!(v["line"].as_u64().is_some_and(|n| n > 1), "{name}: {v}");
            }
        }
        let rent = books("quickbooks-general-ledger.csv")
            .into_iter()
            .find(|v| v["line"] == 7)
            .unwrap();
        assert_eq!(rent["record"]["account"], "Mercury Checking");
        assert_eq!(rent["record"]["amount_minor"], -450_000);
        assert_eq!(rent["record"]["day"], "2025-11-02");
        assert_eq!(rent["record"]["party"], "Harbor Lane Properties");
        assert_eq!(rent["record"]["transaction_type"], "Expense");
        // The other side of the entry, under its own account's heading, carries the same name and type.
        let other = books("quickbooks-general-ledger.csv")
            .into_iter()
            .find(|v| {
                v["record"]["entry"] == rent["record"]["entry"] && v["record"]["account"] == "Rent"
            })
            .unwrap();
        assert_eq!(other["record"]["party"], "Harbor Lane Properties");
        // A row with no name gives null, never an empty string.
        for name in [
            "quickbooks-general-ledger.csv",
            "xero-general-ledger.csv",
            "quickbooks-journal.csv",
        ] {
            for v in books(name) {
                assert!(
                    v["record"]["party"].is_null()
                        || v["record"]["party"].as_str().is_some_and(|p| !p.is_empty())
                );
                assert!(v["record"].get("transaction_type").is_some(), "{name}");
            }
        }
        let xero = books("xero-general-ledger.csv");
        assert!(
            xero.iter().any(|v| v["record"]["party"].is_string()),
            "a Xero ledger names its contacts"
        );
    }

    // An .xlsx card export reads through bytes_of like its CSV: the Type column sets the direction, and each record
    // cites the Excel row.
    #[test]
    fn an_error_cell_in_an_amount_column_is_refused_never_read_as_zero() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../readers/tests/xlsx/error-amount.xlsx");
        let bytes = crate::bytes_of(&path).unwrap();
        let today = time::macros::date!(2026 - 12 - 02);
        assert!(kind_of(&bytes, None, today).is_err());
        let e = records(Kind::BankCsv, &bytes, today, &[0; 32])
            .unwrap_err()
            .to_string();
        assert!(e.contains("line 2") && e.contains("amount"), "{e}");
    }

    #[test]
    fn an_xlsx_card_export_reads_with_purchases_as_money_out() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../readers/tests/xlsx/card-positive.xlsx");
        let bytes = crate::bytes_of(&path).unwrap();
        let today = time::macros::date!(2026 - 12 - 02);
        let kind = kind_of(&bytes, None, today).unwrap();
        let got: Vec<(i64, i64)> = records(kind, &bytes, today, &[0; 32])
            .unwrap()
            .iter()
            .map(|v| {
                (
                    v["line"].as_i64().unwrap(),
                    v["record"]["amount_minor"].as_i64().unwrap(),
                )
            })
            .collect();
        assert_eq!(got, vec![(2, -6299), (3, -1599), (4, 299)]);
    }

    fn masked_str(s: &str) -> String {
        let mut v = Value::String(s.to_owned());
        masked(&mut v);
        v.as_str().unwrap().to_owned()
    }

    #[test]
    fn an_email_in_a_bank_csv_description_cell_is_masked() {
        let mut v = json!({"line": 2, "record":
            {"type": "bank_line", "counterparty": {"name": "PAYMENT FROM jane.doe@example.com"}}});
        masked(&mut v);
        assert_eq!(
            v["record"]["counterparty"]["name"],
            "PAYMENT FROM j***@example.com"
        );
    }

    #[test]
    fn an_email_in_a_bank_file_memo_is_masked() {
        let mut v =
            json!({"line": 5, "record": {"type": "bank_line", "memo": "REF noreply@bank.example"}});
        masked(&mut v);
        assert_eq!(v["record"]["memo"], "REF n***@bank.example");
    }

    #[test]
    fn an_email_in_counterparty_name_is_masked() {
        let mut v = json!({"counterparty": {"name": "Contact a.b+tag@mail.example"}});
        masked(&mut v);
        assert_eq!(v["counterparty"]["name"], "Contact a***@mail.example");
    }

    #[test]
    fn two_emails_in_one_string_are_both_masked() {
        assert_eq!(
            masked_str("from a@example.com to bob@example.net"),
            "from a***@example.com to b***@example.net"
        );
    }

    #[test]
    fn an_email_in_angle_brackets_or_quotes_is_masked() {
        assert_eq!(masked_str("<jane@example.com>"), "<j***@example.com>");
        assert_eq!(masked_str("\"bob@example.org\""), "\"b***@example.org\"");
    }

    #[test]
    fn masking_an_email_twice_changes_nothing() {
        let once = masked_str("jane.doe@example.com");
        assert_eq!(once, "j***@example.com");
        assert_eq!(masked_str(&once), once);
    }

    #[test]
    fn a_handle_a_dotless_host_an_amount_and_a_date_are_left_alone() {
        for s in [
            "@handle",
            "a@b",
            "ping @team now",
            "reach me at user@localhost",
            "balance 4321",
            "2026-11-02",
        ] {
            assert_eq!(masked_str(s), s, "{s}");
        }
    }

    #[test]
    fn a_quantity_at_price_memo_is_left_alone() {
        // A numeric last label (12.50, 1.25) is a price, not a domain, so nothing is masked.
        for s in ["BUY 10@12.50", "3@1.25 ea"] {
            assert_eq!(masked_str(s), s, "{s}");
        }
    }

    #[test]
    fn a_trailing_dot_domain_is_left_alone() {
        // No dot between two non-empty labels: the dot after `example` has an empty last label.
        assert_eq!(masked_str("jane@example."), "jane@example.");
    }

    #[test]
    fn a_sentence_period_after_an_email_is_kept_as_text() {
        assert_eq!(
            masked_str("Email me at jane@example.com."),
            "Email me at j***@example.com."
        );
    }

    #[test]
    fn a_multi_label_domain_is_masked() {
        assert_eq!(
            masked_str("jane@shop.mail.example"),
            "j***@shop.mail.example"
        );
    }

    #[test]
    fn a_non_ascii_local_part_is_left_alone() {
        assert_eq!(masked_str("jos\u{e9}@example.com"), "jos\u{e9}@example.com");
    }

    #[test]
    fn an_ambiguous_date_csv_is_refused_with_the_column_line_and_date_format_remedy() {
        // Every date reads as either month-first or day-first (no day over 12), so the column is ambiguous. The
        // auto-detect refusal must name the column, the line, and the --date-format fix, not just a generic miss.
        let text = b"Date,Description,Amount\n03/04/2026,RENT,-1000.00\n05/06/2026,GYM,-20.00\n";
        let day = Date::from_calendar_date(2026, time::Month::December, 2).unwrap();
        let e = kind_of(text, None, day).unwrap_err();
        assert!(e.contains("column \"Date\""), "{e}");
        assert!(e.contains("from line 2"), "{e}");
        assert!(e.contains("--date-format"), "{e}");
        assert!(!e.contains("no reader reads this file whole"), "{e}");
    }

    #[test]
    fn the_contract_names_itself_and_is_stable() {
        let a = contract();
        assert_eq!(a, contract());
        assert_eq!(a["contract"], CONTRACT);
        assert_eq!(a["schema_version"], schema::VERSION);
        let hash = a["schema_sha256"].as_str().unwrap();
        assert_eq!(hash.len(), 64);
        assert!(hash.bytes().all(|b| b.is_ascii_hexdigit()));
    }
}
