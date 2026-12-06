# Changelog

All notable changes to **rpt-forge** are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to
[Semantic Versioning](https://semver.org/spec/v2.0.0.html) (pre-1.0: minor versions may introduce breaking library API
changes).

## [Unreleased]

### Security & CI
- Added `rustdoc` lint gating (`RUSTDOCFLAGS=-D warnings`), `cargo-deny` license allowlist enforcement, workspace SPDX
  SBOM release uploads + signed SBOM attestations, `zizmor` workflow linting, OpenSSF Scorecard, and `cargo-fuzz`
  targets (`fuzz_rpt_reader`, `fuzz_formula`, `fuzz_metafile`).
- Hardened OOM allocation paths in `metafile` and `rpt-reader` field-table decoding uncovered by fuzzing.

### Documentation & Repository Hygiene
- Synced workspace architecture, build, pipeline, CLI, saved-data, and formula-engine documentation across `docs/` and
  `CONTRIBUTING.md` with the 32-member `rpt-forge` workspace and new security workflows.
- Added [`apps/rpt-viewer/README.md`](apps/rpt-viewer/README.md), `CHANGELOG.md`, and GitHub issue/PR templates.
- Audited crate descriptions and removed leftover machine-specific path comments.

## [0.5.0] - 2026-12-06

Independent **rpt-forge** launch under [`BlueBlock/rpt-forge`](https://github.com/BlueBlock/rpt-forge), evolving from
the pure-Rust `.rpt` decoder, formula engine, and PDF renderer foundation of `MrSrsen/rpt-rs` and `davidkhala/rpt-rs`.

### Highlights
- **Project Identity & Security:** Established **rpt-forge** branding, custom banner/assets, `SECURITY.md` vulnerability
  reporting policy, upstream Acknowledgments, and automated cross-platform release packaging with SLSA build provenance
  attestations and `THIRD-PARTY-NOTICES.md`.
- **Applications (`apps/`):**
  - **`rpt-viewer`** — Native Windows HiDPI Win32 GDI desktop viewer with page thumbnails, Crystal-style Group Tree
    outline, click-to-inspect object panel, zoom, live search, interactive Print Preview, native printing, and
    multi-format export (PDF, SVG, HTML, CSV, JSON, XLSX).
  - **`rpt-mcp`** — Pure-Rust stdio Model Context Protocol (MCP) server exposing 18 tools for inspecting, searching,
    validating, evaluating, exporting, rendering, and anonymizing `.rpt` files with mtime caching.
  - **`rpt-render`** — Added `--xml` / `--xsd` / `--xml-table` ADO.NET DataSet input and `--crystal-font-scale`.
- **Multi-Format Output Backends:**
  - **`rpt-render-svg`** — Pure-Rust, WASM-portable SVG and self-contained HTML preview backends.
  - **`rpt-render-xlsx`** — Pure-Rust, zero-new-dependency, WASM-portable Excel (`.xlsx` / OOXML) workbook backend.
  - **`rpt-render-csv`** — Pure-Rust, WASM-portable CSV, TSV, and JSON row-extraction backends.
  - **`rpt-render-winprint`** — Native Windows GDI printing `PageBackend`, printer enumeration, and offscreen HDC
    renderer.
- **Expanded Data Sources & Text Stack:**
  - **`rpt-db-xml`** — Pure-Rust, WASM-portable XML / ADO.NET DataSet `RowSource` with XSD schema typing.
  - **`rpt-db-json`** — Pure-Rust, WASM-portable JSON and CSV `RowSource` adapters.
  - **`rpt-db-odbc`** — Native Windows ODBC 3.8 `RowSource` (System/User DSNs, Windows Auth SQL Server, Access, Oracle).
  - **`rpt-text-directwrite`** — Native Windows DirectWrite `TextLayout` implementation.
- **Decoder, Formulas, Metafiles & Layout Parity:**
  - Full **EMF**, embedded **EMF+ (GDI+)**, and **WMF** vector playback in `metafile`.
  - Packed+memo saved-data rowset decoding, geographic `MapObject` decoding, `PromptManager` `PromptGroup` definitions,
    report alerts, and object hyperlink PDF URI annotations.
  - **`UflRegistry` / `UflContext`** User Function Library support (with bundled pure-Rust example UFLs) and expanded
    Crystal/Basic formula builtins.
  - Expanded chart rendering (16 chart families including 3D riser/surface, Gantt, gauge, funnel, scatter, bubble,
    radar, stock, histogram) and nested cross-tab pivoting.
