// SPDX-License-Identifier: Apache-2.0
// Runs quarter-ingest.wasm (wasm32-wasip1) the way a host page will: the arguments after the .wasm file are its
// arguments, the working folder is its "." and $HOME is its /home, where the bank-file key lives. Its stdout, stderr
// and exit status are its own, so they can be compared byte for byte with the native binary's.
//
//   node --no-warnings scripts/wasi-run.mjs target/wasm32-wasip1/release/quarter-ingest.wasm read --schema-version FILE
import { readFile } from 'node:fs/promises';
import { WASI } from 'node:wasi';

const [wasmPath, ...args] = process.argv.slice(2);
if (!wasmPath || !process.env.HOME) {
  process.stderr.write('usage: HOME=DIR node scripts/wasi-run.mjs QUARTER_INGEST_WASM ARG...\n');
  process.exit(2);
}
const wasi = new WASI({
  version: 'preview1',
  args: ['quarter-ingest', ...args],
  env: { HOME: '/home' },
  preopens: { '.': process.cwd(), '/home': process.env.HOME },
  returnOnExit: true,
});
const module = await WebAssembly.compile(await readFile(wasmPath));
const instance = await WebAssembly.instantiate(module, wasi.getImportObject());
process.exitCode = wasi.start(instance);
