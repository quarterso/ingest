# Security policy

No independent security review of this code has been done.

## Reporting a problem

Send an email to hello@quarterfi.com with the word Security in the subject. Please do not open a public issue for a problem that could put someone at risk.

Say what you found, the commit you tested, and the smallest input or steps that show it. A failing test is the most useful report.

There is no bug bounty. We do not promise a response time.

## In scope

- **Masking:** text where `mask` leaves a run of six or more digits, or shows a card number that the stated rules say it hides. The rules and their limits are in `docs/threat-model.md`.
- **The MCP file server reaching outside its folder:** `quarter-ingest mcp --root FOLDER` serving, listing or reading a file outside the folder, or following a link that leads out of it.
- **The fingerprint key:** the bank-file fingerprint key (`ingest.key`) written or read with wider permissions than the code states, or a path accepted that the stated rules say it refuses.
- **Canonical record bytes:** two different records that give the same bytes or the same hash, or one record that gives different bytes in two runs of this code.

## Out of scope

- The limits already listed in `docs/threat-model.md` and in the crate READMEs, such as what masking does not catch.
- Problems in dependencies. Report those to their maintainers; tell us too if they change what this code can promise.

## Supported versions

Only the latest commit on the main branch. There is no released version yet.
