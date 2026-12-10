// SPDX-License-Identifier: Apache-2.0
// quarter-ingest: check and read finance export files on this machine, and serve them to an AI assistant over MCP.
// It reads files only. It opens no network connection and stores nothing.
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use readers::check::{Kind, NAMES};
use time::{Date, OffsetDateTime};

mod clean;
mod key;
mod mcp;
mod read;

// Larger than any reader takes, so a reader's own size refusal is the one a person sees.
pub const MAX_READ: u64 = 64 << 20;

#[derive(Parser)]
#[command(
    name = "quarter-ingest",
    version,
    about = "Check and read finance export files. Reads only; no network."
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Say what a file is, which reader reads it, and every problem in it at once
    Check {
        file: PathBuf,
        /// Read it as this kind only
        #[arg(long = "as", value_parser = NAMES)]
        kind: Option<String>,
        /// A books file's currency, a 3-letter ISO 4217 code: without it books are read as USD, and a file that names
        /// another currency is refused
        #[arg(long, value_name = "CODE")]
        currency: Option<String>,
        /// An Account List export, whose Type column gives each account's side; a general ledger that writes each
        /// amount in its account's own sense (with a Distribution account column) needs it
        #[arg(long)]
        accounts: Option<PathBuf>,
    },
    /// Print the file's records as JSON lines, each with the line it came from
    Read {
        file: PathBuf,
        /// Read it as this kind; without it, the first kind that reads the whole file
        #[arg(long = "as", value_parser = NAMES)]
        kind: Option<String>,
        /// What the MCP server always does: long digit runs, card numbers and email addresses are masked; names are not
        #[arg(long)]
        mask: bool,
        /// The output format; JSON lines is the only one
        #[arg(long, value_parser = ["jsonl"], default_value = "jsonl")]
        format: String,
        /// Print a first line naming the record contract, so a caller can refuse one it does not know; for a bank
        /// file it also lists each account's closing balance
        #[arg(long)]
        schema_version: bool,
        /// An Account List export, whose Type column gives each account's side; a general ledger that writes each
        /// amount in its account's own sense (with a Distribution account column) needs it
        #[arg(long)]
        accounts: Option<PathBuf>,
        // Boxed: ten column options would make every Command as large as this one.
        #[command(flatten)]
        csv: Box<read::CsvArgs>,
        #[command(flatten)]
        key: key::KeyArgs,
    },
    /// Write the file's records as a typed CSV and JSON lines, with a report of its kind, columns and problems
    Clean {
        file: PathBuf,
        /// A new folder for records.csv, records.jsonl and report.json; an existing one is refused
        #[arg(long)]
        out: PathBuf,
        /// Read it as this kind; without it, the first kind that reads the whole file
        #[arg(long = "as", value_parser = NAMES)]
        kind: Option<String>,
        /// What the MCP server always does: long digit runs, card numbers and email addresses are masked; names are not
        #[arg(long)]
        mask: bool,
        #[command(flatten)]
        key: key::KeyArgs,
    },
    /// Serve MCP on stdio: an assistant may list, check and read files under this folder, and nothing else
    Mcp {
        /// The folder the assistant may read; nothing outside it is opened
        #[arg(long)]
        root: PathBuf,
        #[command(flatten)]
        key: key::KeyArgs,
    },
}

// An Excel workbook (.xlsx) is read as the CSV it would save as, row for row (readers::xlsx), so every reader reads it
// and every record cites the row a person sees in Excel.
pub fn bytes_of(path: &Path) -> std::io::Result<Vec<u8>> {
    let mut out = Vec::new();
    std::fs::File::open(path)?
        .take(MAX_READ)
        .read_to_end(&mut out)?;
    match readers::xlsx::to_csv(&out) {
        Ok(Some(csv)) => Ok(csv),
        Ok(None) => Ok(out),
        Err(why) => Err(std::io::Error::new(std::io::ErrorKind::InvalidData, why)),
    }
}

// A refusal of a workbook says "file", not "CSV file": the workbook is read as the CSV it would save as, but the person
// gave an .xlsx. A refusal of a CSV keeps its wording.
pub fn workbook_noun(path: &Path, why: String) -> String {
    let mut head = [0u8; 4];
    let xlsx = std::fs::File::open(path)
        .and_then(|mut f| f.read_exact(&mut head))
        .is_ok()
        && head == *b"PK";
    if xlsx {
        why.replacen("refusing this CSV file: ", "refusing this file: ", 1)
    } else {
        why
    }
}

// The contract first, when asked, then the records: a file that is refused prints nothing on stdout.
fn print_read(file: &Path, found: Kind, got: read::Read, schema_version: bool, mask: bool) {
    let name = file.file_name().map(|n| n.to_string_lossy().into_owned());
    if schema_version {
        let mut head = read::contract();
        if !got.statements.is_empty() {
            head["statements"] = got.statements.into();
        }
        if let Some(summary) = got.summary.as_object() {
            for (k, v) in summary {
                head[k] = v.clone();
            }
        }
        println!("{head}");
    }
    for mut r in got.lines {
        r["file"] = name.clone().into();
        r["kind"] = found.name().into();
        if mask {
            read::masked(&mut r);
        }
        println!("{r}");
    }
}

// `read --accounts`: a QuickBooks general ledger's lines, read with its Account List.
fn print_ledger(
    file: &Path,
    bytes: &[u8],
    list: &Path,
    schema_version: bool,
    mask: bool,
) -> Result<(), String> {
    let got = read::read_books_with(bytes, &account_list(list)?).map_err(|e| e.to_string())?;
    print_read(file, Kind::Books, got, schema_version, mask);
    Ok(())
}

// The Account List given with --accounts, read as QuickBooks account types.
fn account_list(path: &Path) -> Result<readers::books::AccountTypes, String> {
    let bytes = bytes_of(path).map_err(|e| format!("{}: {e}", path.display()))?;
    readers::books::AccountTypes::read(&bytes, readers::csv::CURRENCY)
        .map_err(|e| format!("{}: {e}", path.display()))
}

// The fingerprint key, read or made only for a bank file, whose account fingerprints it keys: reading any other kind
// keeps nothing on disk.
fn key_for(kind: Kind, key: &key::KeyArgs) -> Result<[u8; 32], String> {
    if kind == Kind::BankFile {
        key.key()
    } else {
        Ok([0; 32])
    }
}

// `check`: a books file with its Account List or its stated currency, or any file as it reads.
fn checked(
    bytes: &[u8],
    kind: Option<Kind>,
    accounts: Option<PathBuf>,
    currency: Option<String>,
    today: Date,
) -> Result<serde_json::Value, String> {
    Ok(match (accounts, currency) {
        (Some(_), Some(_)) => {
            return Err(
                "--accounts reads a QuickBooks ledger as USD; give it without --currency".into(),
            );
        }
        (Some(list), None) => readers::check::books_with_accounts(bytes, &account_list(&list)?),
        (None, Some(c)) if readers::books::names_a_report(bytes) => {
            readers::check::books_in(bytes, &c.to_ascii_uppercase())
        }
        (None, Some(_)) => return Err("--currency in check reads a books file".into()),
        (None, None) => read::checked(bytes, kind, today),
    })
}

fn run(cli: Cli) -> Result<(), String> {
    let today = OffsetDateTime::now_utc().date();
    let kind = |k: &Option<String>| k.as_deref().and_then(Kind::named);
    match cli.command {
        Command::Check {
            file,
            kind: k,
            currency,
            accounts,
        } => {
            let bytes = bytes_of(&file).map_err(|e| format!("{}: {e}", file.display()))?;
            let out = checked(&bytes, kind(&k), accounts, currency, today)?;
            println!(
                "{}",
                serde_json::to_string_pretty(&out).map_err(|e| e.to_string())?
            );
            Ok(())
        }
        Command::Read {
            file,
            kind: k,
            mask,
            format: _,
            schema_version,
            accounts,
            csv,
            key,
        } => {
            let bytes = bytes_of(&file).map_err(|e| format!("{}: {e}", file.display()))?;
            let noun = |why: String| workbook_noun(&file, why);
            if let Some(list) = accounts {
                if !matches!(kind(&k), None | Some(Kind::Books)) || csv.given() {
                    return Err("--accounts reads a QuickBooks general ledger, as books".into());
                }
                return print_ledger(&file, &bytes, &list, schema_version, mask);
            }
            // --currency alone, on a books file: the books' currency, never a bank CSV option.
            if let Some(c) = csv.currency.as_deref().filter(|_| {
                !csv.given_besides_currency()
                    && matches!(kind(&k), None | Some(Kind::Books))
                    && readers::books::names_a_report(&bytes)
            }) {
                let got = read::read_books_in(&bytes, &c.to_ascii_uppercase())
                    .map_err(|e| noun(e.to_string()))?;
                print_read(&file, Kind::Books, got, schema_version, mask);
                return Ok(());
            }
            let given = match (csv.given(), kind(&k)) {
                (false, given) => given,
                (true, None | Some(Kind::BankCsv)) => Some(Kind::BankCsv),
                (true, Some(other)) => {
                    return Err(format!(
                        "--date-format and the column options read a bank CSV only, not {}",
                        other.name()
                    ));
                }
            };
            let found = read::kind_of(&bytes, given, today).map_err(noun)?;
            let key = key_for(found, &key)?;
            let got = read::read_file(found, &bytes, today, &key, &csv)
                .map_err(|e| noun(e.to_string()))?;
            print_read(&file, found, got, schema_version, mask);
            Ok(())
        }
        Command::Clean {
            file,
            out,
            kind: k,
            mask,
            key,
        } => {
            let bytes = bytes_of(&file).map_err(|e| format!("{}: {e}", file.display()))?;
            let key = key_for(read::kind_of(&bytes, kind(&k), today)?, &key)?;
            let name = file
                .file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
            let cleaned = clean::clean(&name, &bytes, kind(&k), today, &key, mask)?;
            clean::write(&out, &cleaned).map_err(|e| format!("{}: {e}", out.display()))?;
            eprintln!(
                "{} records as {} into {}: {}",
                cleaned.report["records"],
                cleaned.report["kind"].as_str().unwrap_or("?"),
                out.display(),
                clean::OUTPUTS.join(", ")
            );
            Ok(())
        }
        Command::Mcp { root, key } => {
            mcp::serve(&root, today, key.key()?).map_err(|e| e.to_string())
        }
    }
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("quarter-ingest: {e}");
            ExitCode::FAILURE
        }
    }
}
