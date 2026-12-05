# Contributing

Thanks for helping. Questions, ideas and "how do I" belong in [Discussions](https://github.com/quarterso/ingest/discussions).
Bugs and concrete feature requests are issues. Issues labelled **good first issue** are small, well scoped and a
good way in. Everyone here follows the [code of conduct](CODE_OF_CONDUCT.md).

Never attach a real bank file, account number or customer name to an issue or pull request. Use the synthetic files
in `fixtures/`, or make your own.

## Build and test

You need the Rust toolchain named in `rust-toolchain.toml` and, for one test file, `python3` (3.11 or later, standard
library only). The crates build on Linux and macOS.

Run all of these before you send a change. CI runs the same ones.

```sh
cargo build --locked
cargo test --workspace --locked
cargo clippy --locked --all-targets -- -D warnings
cargo fmt --check
cargo doc --locked --no-deps
cargo deny check
QUARTER_INGEST_BIN=target/debug/quarter-ingest python3 -I -W error::ResourceWarning -m unittest discover -s python/tests
python3 -I scripts/release-check.py
sh examples/run-all.sh
```

The Python client (`python/quarter/files.py`) reads through the built `quarter-ingest` binary; set `QUARTER_INGEST_BIN`
to it to run the client's tests against the real reader. Python changes keep to the standard library.

## Code rules

- Smallest correct change, in the style of the file you are in.
- Tests with every change. A fix comes with a test that fails without it.
- Comments are one line and say why, not what. Name things so that most code needs none.
- No dead code, no commented-out code, no unused parameters, no code for a need nobody has yet.
- No `unsafe`. The workspace forbids it.
- No new dependency without a reason in the pull request. `deny.toml` lists the licenses in use; a dependency under any other license is a decision, not a default.
- Every example in a README is run by `cargo test`. If you add an example, make it a Rust code block that passes as a doctest, or extend the test that runs the command blocks.
- The example in `examples/ingest/` checks its own output. A changed command updates it; CI runs it.
- A user-visible change adds a line to CHANGELOG.md, written so someone could share it.
- Plain, short sentences in docs and error messages. An error says what was wrong and what to send instead.

## Changes to the record contract

The canonical bytes of a record are a format that other programs read (the `quarter-files-read/1` contract). A change
to them changes hashes and the schema version.

- Do not change them without a new schema version and a changelog entry.
- Keep the readers and `crates/schema` in step, and update the fixtures whose expected output pins the bytes.

## Sign-off

This project uses the Developer Certificate of Origin (https://developercertificate.org) and has no contributor license agreement. Sign off every commit:

```sh
git commit -s
```

That adds a `Signed-off-by` line with your name and email address. By adding it you state that you wrote the change or have the right to submit it under the Apache License 2.0.

## Security problems

Do not open a public issue. See `SECURITY.md`.
