# Quarter Ingest

Read your finance export files on your own machine, and serve a folder of them to an AI assistant over MCP. One binary, no network, nothing stored. It tells you what a file is, reads it into typed records, and lists every problem at once.

## Install

```sh
brew install quarterso/tap/quarter-ingest
```

Homebrew on macOS (Apple silicon or Intel) or Linux x86_64. The formula downloads this repository's release archive and checks its SHA-256. Or download the archive for your system from the [latest release](https://github.com/quarterso/ingest/releases/latest) and verify it (below), or build from source with `cargo build --locked`.

## Run it in 60 seconds

Build the binary and run the example. It takes the sample BAI2 statement in `fixtures/bankfiles/operating.bai` through `check`, `read` and `clean`.

```sh
cargo build --locked
sh examples/ingest/run.sh
```

Expected output:

```
ingest: ok (4 records; output in /tmp/tmp.XXXXXX)
```

With `quarter-ingest` installed, skip the build and run the same example against it:

```sh
QUARTER_INGEST_BIN="$(command -v quarter-ingest)" sh examples/ingest/run.sh
```

## Your own files

`quarter-ingest` reads bank files and processor, seller and books exports. Point it at an export you downloaded:

```sh
quarter-ingest check your-statement.bai            # what it is, which reader, every problem at once (JSON)
quarter-ingest read  your-statement.bai            # the records as JSON lines, each citing its source line
quarter-ingest clean your-statement.bai --out out  # records.csv, records.jsonl and report.json into a new folder
```

Where each export comes from:

- **Bank file** (BAI2, camt.053, OFX/QFX, NACHA): your bank's cash-management or statement download.
- **Stripe**: Dashboard, Balance -> payout reconciliation, or an itemized balance-change report.
- **Shopify**: Finances -> Payouts (and payout transactions).
- **PayPal**: Reports -> Activity download, or the settlement report.
- **QuickBooks / Xero books**: the general ledger, journal, trial balance, account list, receivables aging summary or payables aging summary export. QuickBooks Online's current general ledger writes each amount in its account's own sense, so read it with its Account List: `quarter-ingest read LEDGER.csv --accounts ACCOUNT-LIST.csv` (Reports, Account List, export as CSV).

Any CSV export can also be given as the Excel workbook (.xlsx) it was saved as: the one visible sheet is read row for
row, so a record cites the row you see in Excel, and dates in date formats read as dates. A workbook with more than one
visible sheet is refused with the sheet names; save the sheet you mean on its own. Older .xls workbooks are not read.

`--as KIND` forces a reader; without it, the first reader that reads the whole file wins. `KIND` is one of: `bank-file`, `stripe`, `paypal-activity`, `shopify-payout-transactions`, `shopify-payouts`, `adyen-settlement-details`, `amazon-settlement`, `paypal-settlement`, `books`, `vendors`, `csv`, `stripe-events` (a processor's event export, one JSON event per line) and `events-log` (an app's processed-event log).

## What it answers, and what it refuses

- **check** prints JSON: the file's kind, which reader read it, its SHA-256, and every problem found (bad rows, dropped references, unsupported fields). It exits 0 even when it lists problems; the problems are in the JSON.
- **read** prints one JSON line per record, each with the `line` it came from, the `record`, the `file` and the `kind`. With `--schema-version` the first line is the record contract (`quarter-files-read/1`) so a caller can refuse a record shape it does not know. With `--mask`, long digit runs, card numbers and email addresses are masked; names are not.
- **clean** writes `records.csv` (typed, money in minor units), `records.jsonl` and `report.json` into a new folder. An existing folder is refused, so nothing is overwritten.
- **mcp --root FOLDER** serves `list_files`, `check_file` and `read_file` over stdio. Paths outside the folder are refused, and so are links that lead out of it. What the assistant sees is always masked as `read --mask`.
- **A refusal** prints nothing on stdout, names the reason on stderr (`quarter-ingest: ...`), and exits non-zero. Vendor lists are refused by `read` and `clean` because they hold bank details; use `check` on them.

## Limits

- What each reader was tested on, and what it does not read, is in [FORMATS.md](FORMATS.md). Not read at all today: MT940, QIF, camt.052 and camt.054, IIF, NetSuite, Square.
- What masking catches and misses, the fingerprint-key rules, and the record's canonical bytes are in [docs/threat-model.md](docs/threat-model.md). The masking invariant is pinned by `masking_holds_on_random_strings` in `crates/schema/src/gate.rs`.
- The reader and contract behaviour is pinned by the tests in `crates/readers/tests/`, `crates/quarter-files/tests/read_contract.rs` and `crates/quarter-files/tests/events_contract.rs`, and by the expected-output fixtures under `fixtures/`.
- The crates build on Linux and macOS, not Windows.
- The same binary also builds for WebAssembly (`wasm32-wasip1`), so a web page can read files with it and nothing leaves the browser. CI runs every fixture through both builds and fails if the output, errors or exit status differ (`scripts/wasm-parity.sh`). The one known difference is the number in an operating-system error, such as a missing file.

## Use it with the rest

- **`quarter`**: the `quarter` command hands `quarter ingest` off to this binary, and pins the record contract it expects.
- **MCP**: `quarter-ingest mcp --root /path/to/exports` is a read-only MCP server for an AI assistant.

```json
{"mcpServers": {"quarter-ingest": {"command": "quarter-ingest", "args": ["mcp", "--root", "/path/to/exports"]}}}
```

- **The Claude plugin**: the Quarter plugin's money skills call `quarter-ingest`.

## Verify a download

Once a release is published, each archive carries SHA-256 checksums and build provenance.

```sh
sha256sum -c SHA256SUMS
gh attestation verify quarter-<version>-<target>.tar.gz --repo quarterso/ingest
```

## Not done yet

- **No published release yet.** The 60-second run builds from source; the download-and-verify path above is not yet exercisable.
- **Exit codes.** The shared convention is 0 all clear, 1 something needs a look, 2 refused or misused. Today `quarter-ingest` exits 0 on success (including when `check` lists problems), 1 on a refusal or error, and 2 only on a usage error (from the argument parser). Distinguishing "needs a look" from "all clear", and giving refusals their own code 2, is not wired yet. This is a split with no behaviour change; the exit-code work is a later PR.
- **No `--json` toggle.** Output is already machine-readable by default: `check` prints JSON, `read` prints JSON lines, `clean` writes `report.json`. There is no separate human format to switch away from, so there is no `--json` flag.
- **Corpus number.** FORMATS.md's sample counts (for example, 133 of 332 files across the readers) were measured against an earlier engine build over a local collection of public sample files that is not part of this repository. Before any number is quoted, rerun it on this build; the collection is not on this machine.
- **Next readers**, in roadmap order: port the Revolut reader from the engine bundle; `quarter-ingest check` on any file saying which reader and why not.

---

Quarter Ingest is one of the Quarter open finance tools. See the family page at https://quarterfi.com/tools.
