**What this changes and why.** One or two sentences. Link the issue or Discussion if there is one.

**How you tested it.**
- [ ] A test that fails without this change and passes with it
- [ ] `cargo test --workspace --locked`, `cargo clippy --locked --all-targets -- -D warnings` and `cargo fmt --check`
- [ ] The Python client tests (`QUARTER_INGEST_BIN=target/debug/quarter-ingest python3 -m unittest discover -s python/tests`), for a change to `read`'s output or the client
- [ ] `sh examples/run-all.sh`

**Anything a reviewer should look at closely** (the record contract or canonical bytes, a new dependency, a changed output).

Commits are signed off (`git commit -s`), as CONTRIBUTING.md explains.
