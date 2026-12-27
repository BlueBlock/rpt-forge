# `rpt-forge-wasm`

Thin, zero-dependency WebAssembly / JavaScript bindings for [`rpt-forge`](../../README.md) backed by [`crates/rpt-wasm`](../../crates/rpt-wasm).

Run offline Crystal Reports (`.rpt` and `.rpt.kdl`) inspection, conversion, and multi-format rendering (`pdf`, `svg`, `html`, `csv`, `tsv`, `json-rows`, `xlsx`) directly inside **Node.js**, **Bun**, **Deno**, **Cloudflare Workers**, or **browsers** — with zero native binaries and zero server uploads.

## Build locally

Requires Rust with the `wasm32-unknown-unknown` target and `wasm-bindgen-cli` matching the workspace `Cargo.lock` version:

```sh
rustup target add wasm32-unknown-unknown
bash scripts/build-wasm.sh
```

This builds `crates/rpt-wasm` in `--release` mode and generates dual bundles in `packages/rpt-forge-wasm/dist/`:
- `dist/node/` (`--target nodejs`, CommonJS + `.d.ts` + `.wasm`)
- `dist/web/` (`--target web`, ES module + `.d.ts` + `.wasm`)

Run the Node.js end-to-end test suite:

```sh
cd packages/rpt-forge-wasm
npm test
```

## Usage (Node.js)

```mjs
import fs from "node:fs";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const rpt = require("./dist/node/rpt_wasm.js");

const bytes = fs.readFileSync("report.rpt");

// 1. Inspect metadata, tables, extracted SQL, parameters, formulas, alerts & coverage
const overview = JSON.parse(rpt.inspectRpt(bytes));
console.log(overview.crystalVersion, overview.counts, overview.sql);

// 2. Convert .rpt -> open-format .rpt.kdl or full JSON
const kdl = rpt.rptToKdl(bytes);
const json = rpt.rptToJson(bytes);

// 3. Render offline from embedded saved data or inline JSON / CSV / XML rows
const pdf = rpt.renderRpt(bytes, JSON.stringify({
  format: "pdf",
  fontMap: { Calibri: "Liberation Sans" },
  uflPack: "common",
  pages: "1-5",
}));
fs.writeFileSync("out.pdf", pdf.bytes);
console.log(JSON.parse(pdf.metadataJson()));
pdf.free();
```

## Usage (Browser / ESM)

```js
import init, { inspectRpt, renderRpt } from "./dist/web/rpt_wasm.js";

await init();
const bytes = new Uint8Array(await file.arrayBuffer());
const overview = JSON.parse(inspectRpt(bytes));
const html = renderRpt(bytes, JSON.stringify({ format: "html" }));
document.getElementById("preview").srcdoc = html.text();
html.free();
```

## Exported API

| Function | Returns | Description |
| --- | --- | --- |
| `version()` | `string` | Compiled `rpt-forge` workspace version |
| `inspectRpt(bytes)` | `string` (JSON) | High-level report overview, tables, SQL, parameters, formulas, alerts, coverage |
| `inspectKdl(kdl)` | `string` (JSON) | Same overview parsed from `.rpt.kdl` text |
| `rptToKdl(bytes)` | `string` | Canonical `.rpt.kdl` conversion |
| `rptToJson(bytes)` | `string` (JSON) | Exhaustive decoded `Report` JSON model |
| `kdlToJson(kdl)` | `string` (JSON) | Decoded `Report` JSON model from `.rpt.kdl` |
| `renderRpt(bytes, optionsJson?)` | `WasmRenderOutput` | Render `.rpt` to `pdf`, `svg`, `html`, `csv`, `tsv`, `json-rows`, or `xlsx` |
| `renderKdl(kdl, optionsJson?)` | `WasmRenderOutput` | Render `.rpt.kdl` with inline `jsonData` / `csvData` / `xmlData` |

`WasmRenderOutput` exposes `.bytes` (`Uint8Array`), `.text()` (`string`), `.format` (`string`), `.pageCount` (`number`), `.rowCount` (`number`), `.metadataJson()` (`string`), and `.free()`.

## Security & Stewardship

See [SECURITY.md](https://github.com/BlueBlock/rpt-forge/blob/main/SECURITY.md#ownership--supply-chain-stewardship) for vulnerability reporting and my ownership & supply-chain stewardship commitments (not for sale, public notice before maintainer changes, CI-attested releases, and SSH-signed commits/tags).
