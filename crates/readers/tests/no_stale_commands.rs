// SPDX-License-Identifier: Apache-2.0
// The binary split out of the `quarter` monorepo is `quarter-ingest`; it has no `quarter import`, `quarter files`
// or `quarter run` subcommands. A refusal or other user-facing string that names one of those tells a person to
// run a command that does not exist. This guards every string literal in the crate's source against them, so a new
// refusal copied from the old monorepo is caught before it ships.
use std::path::PathBuf;

// Commands the split binary does not expose. A user-facing string must never name one.
const STALE: [&str; 3] = ["quarter import", "quarter files", "quarter run"];

fn rust_sources(dir: &PathBuf, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn no_user_facing_string_names_a_command_the_binary_does_not_expose() {
    let src: PathBuf = [env!("CARGO_MANIFEST_DIR"), "src"].iter().collect();
    let mut files = Vec::new();
    rust_sources(&src, &mut files);
    assert!(
        !files.is_empty(),
        "found no source files under {}",
        src.display()
    );
    for file in files {
        let text = std::fs::read_to_string(&file).unwrap();
        for stale in STALE {
            assert!(
                !text.contains(stale),
                "{} names `{stale}`, a command the split binary does not expose; \
                 point it at `quarter-ingest read --as KIND` instead",
                file.display()
            );
        }
    }
}
