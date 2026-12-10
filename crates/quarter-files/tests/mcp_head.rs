// SPDX-License-Identifier: Apache-2.0
// MCP read_file's head is the CLI's head line (`read --schema-version`) without its contract fields: the binary's
// two answers, compared. Assert messages name the fixture, never the head.
use std::io::Write as _;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use serde_json::{Value, json};

const CONTRACT_FIELDS: [&str; 4] = [
    "contract",
    "tool_version",
    "schema_version",
    "schema_sha256",
];

const FILES: [&str; 8] = [
    "xero/gl-one-sided-payment.xlsx",
    "xero/gl-two-invoices-shared-tax-reference.xlsx",
    "xero/gl-opening-not-stated.xlsx",
    "books/quickbooks-general-ledger.csv",
    "books/xero-account-transactions.xlsx",
    "bankfiles/variants/csv-month-first.csv",
    "bankfiles/operating.bai",
    "bankfiles/operating.ofx",
];

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .canonicalize()
        .unwrap()
}

// A config folder of the test's own, so the fingerprint key is never made in the home folder.
fn config() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("quarter-ingest-mcp-head-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

// The CLI head line without its contract fields. No string in these fixtures' heads is one masking changes (a bank
// reader already shows only an account's last four), so the masked MCP head must equal it exactly.
fn cli_head(path: &str) -> Value {
    let out = Command::new(env!("CARGO_BIN_EXE_quarter-ingest"))
        .args(["read", "--schema-version"])
        .arg(fixtures().join(path))
        .env("XDG_CONFIG_HOME", config())
        .output()
        .unwrap();
    assert!(out.status.success(), "{path}: read succeeds");
    let first = String::from_utf8(out.stdout).unwrap();
    let mut head: Value = serde_json::from_str(first.lines().next().unwrap()).unwrap();
    let map = head.as_object_mut().unwrap();
    for k in CONTRACT_FIELDS {
        assert!(map.remove(k).is_some(), "{path}: the CLI head names {k}");
    }
    head
}

// Every file's head from one MCP session.
fn mcp_heads() -> Vec<Value> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_quarter-ingest"))
        .args(["mcp", "--root"])
        .arg(fixtures())
        .env("XDG_CONFIG_HOME", config())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let mut stdin = child.stdin.take().unwrap();
        writeln!(
            stdin,
            "{}",
            json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {}})
        )
        .unwrap();
        for (id, path) in FILES.iter().enumerate() {
            let msg = json!({"jsonrpc": "2.0", "id": id + 1, "method": "tools/call",
                "params": {"name": "read_file", "arguments": {"path": path, "limit": 1}}});
            writeln!(stdin, "{msg}").unwrap();
        }
    }
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "mcp exits cleanly");
    String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .skip(1)
        .map(|l| {
            let v: Value = serde_json::from_str(l).unwrap();
            assert_eq!(v["result"]["isError"], false, "read_file answers");
            v["result"]["structuredContent"]["head"].clone()
        })
        .collect()
}

#[test]
fn the_mcp_head_is_the_cli_head_line_without_its_contract() {
    let heads = mcp_heads();
    assert_eq!(heads.len(), FILES.len());
    for (path, mcp) in FILES.iter().zip(&heads) {
        let cli = cli_head(path);
        assert!(
            !cli.as_object().unwrap().is_empty() || *path == "books/quickbooks-general-ledger.csv",
            "{path}: the CLI head says something"
        );
        assert!(*mcp == cli, "{path}: MCP head equals the CLI head line");
        for k in CONTRACT_FIELDS {
            assert!(mcp.get(k).is_none(), "{path}: the MCP head leaves out {k}");
        }
    }
}
