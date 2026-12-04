# Changelog

All notable changes to Quarter Ingest are recorded here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project aims at [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- Quarter Ingest is now its own repository, split out of the `quarter` monorepo with its history intact: the `readers`, `schema` and `quarter-files` crates, the `quarter.files` Python client, the `examples/ingest` job, and the fixtures its tests read.

### Changed

- The workspace holds only the ingest crates (`crates/readers`, `crates/schema`, `crates/quarter-files`); the receipt crate moved to its own repository.
- `python/tests/test_files.py` reads its payouts sample from `fixtures/exports/payouts.csv`, a copy kept in this repository, instead of a path in another tool's examples.
- `SECURITY.md`, `CONTRIBUTING.md`, `NOTICE` and `docs/threat-model.md` are cut to the ingest tool; the receipt, verifier and plugin parts moved with their repositories.

The reader, contract and masking behaviour is unchanged from the split point.
