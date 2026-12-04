#!/bin/sh
# Every example, from the repository root after `cargo build --locked`. CI runs this.
set -eu
for d in ingest; do
  sh "examples/$d/run.sh"
done
