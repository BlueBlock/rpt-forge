# Roadmap

## Laser-Focused Mission

**`rpt-forge` is a vendor-independent, high-fidelity Crystal Reports (`.rpt`) runtime and migration/preservation bridge.**

The project exists to do **two tightly coupled jobs — and nothing else**:

1. **High-Fidelity `.rpt` Runtime & Verification Oracle (Day-1 Escape & Preservation):**
   Execute and render existing `.rpt` files faithfully across Linux, macOS, Windows, containers, and WebAssembly with
   zero SAP runtime or Windows dependency — so organizations can run legacy portfolios immediately, preserve archival
   `.rpt` assets indefinitely, and generate deterministic ground-truth outputs (data rows + PDF/PNG pages) to verify
   migrations.
2. **High-Fidelity Open-Format Conversion & Migration Off-Ramp (`.rpt` → Open Spec → Modern Stack):**
   Decode proprietary binary `.rpt` files losslessly into an open, human- and AI-readable representation
   (`.rpt.kdl` + sidecar assets, exhaustive JSON, extracted SQL, parsed formulas, and `rpt-mcp` tools) so teams and AI
   assistants can inspect, lightly adjust during transition, and migrate cleanly *away* from `.rpt` into mainstream
   target stacks (HTML/CSS→PDF, Typst, QuestPDF, BI, SQL/code).

```text
Day-1 runtime & oracle: .rpt     ──(rpt-reader)────▶ rpt-model ──▶ PDF / CSV / XLSX / SVG / HTML
Open-format bridge:     .rpt     ──(rpt kdl / json)▶ .rpt.kdl / JSON / SQL / MCP ──▶ AI / team migration to modern stack
Transition edits:       .rpt.kdl ──(rpt-kdl parse)─▶ rpt-model ──▶ verified render equivalence against original .rpt
```

**Target Outcome:** A focused, rock-solid open-source **v1.0** legacy `.rpt` runtime and migration toolkit.

---

## Decision Gate (Scope Filter)

Before starting any new crate, CLI command, format change, or UI feature, evaluate it against this binary filter:

> **Does this directly improve (A) high-fidelity `.rpt` runtime parity & verification-oracle accuracy, or (B) high-fidelity `.rpt` extraction & migration off `.rpt` into modern stacks?**

If the answer is **no**, do not build it.

### Explicit Non-Goals (Cut or Frozen)

- **Cut — Visual Band Designer:** Never build a GUI report designer. Teams should not author new reports in Crystal's
  paradigm, and building a designer is a multi-year distraction from runtime parity and migration quality.
- **Cut — Destination Authoring Ecosystem (`.rptx` bundles & v2 format extensions):** `.rpt.kdl` is strictly an open,
  lossless interchange, inspection, and transition format mirroring `.rpt` semantics — **not** a competing long-term
  reporting format. Once a team migrates off `.rpt`, they should land in mainstream technology they already own.
- **Kept Current (Engine Parity) — `rpt-viewer` & `rpt-render-winprint`:** Keep `rpt-viewer` aligned with core
  `rpt-render` capabilities (e.g., `.rpt.kdl` loading, `--font-dir`, layout/export parity) and keep
  `rpt-render-winprint` compiling cleanly; avoid unrelated Win32 UI polish or visual designer sprawl. Keep primary
  feature investment focused on the headless cross-platform library/CLI/container and `rpt-mcp` surfaces.
- **Out of Scope — General Binary `.rpt` Semantic Writer:** Keep byte-level write hygiene (`rpt anonymize`,
  `rpt reencode`, `rpt patch`); do not invest in general `rpt-model` → binary `.rpt` TSLV lowering.

---

## Priority 1 — High-Fidelity `.rpt` Runtime & Verification Oracle (Core Moat)

High-fidelity execution is what makes `rpt-forge` trustworthy both as a Day-1 SAP replacement and as a ground-truth
oracle when verifying migrated reports:

- **Enterprise data & query parity:** Prioritize **PostgreSQL**, **SQL Server (MSSQL)**, and **IBM DB2 / Oracle**
  readiness — real-world SQL/parameter edge cases across PostgreSQL, MSSQL, DB2, Oracle, SQLite, ODBC, and
  XML/JSON/CSV adapters *(shipped: `QESession` stored-procedure call routing, IBM DB2 & Oracle SQL dialects across
  `rpt-query`/`rpt sql`/`rpt-mcp`/`rpt-db-odbc`, and host-pushed `--json`/`--csv` with stdin, joins, and subreport
  `ScopeData` in `rpt-render`; pure-Rust MySQL/MariaDB deferred unless demanded)*.
- **Visual, layout & formula parity:** Close remaining rare record families (OLAP grids, Alerts, Flash/Xcelsius,
  XML/XSLT export definitions) as clean-room probe fixtures arrive *(shipped: multi-level N×M cross-tabs with full-axis
  `GridRowColumnValue` & `CurrentFieldValue` conditional cell/header/column-total formatting, `0x0126 ChartDataLayout`
  detail-label decoding, group-scoped Gantt charts with expanded `"For @<group>"` auto-subtitles, scatter negative-X &
  manual axis ranges, geographic `MapObject` choropleth tile-map rendering, UAX #9 RTL BiDi visual reordering in
  `rpt-render-pdf`, and opt-in dynamic `PictureObject.location_formula` via `ImageResolver`)*.
- **Corpus consolidation *(Shipped)*:** All 28/28 [Solstice corpus](solstice-corpus-requirements.md) reports + base
  template are committed and passing L1/L3 baselines; legacy `tests/meridian/` and `apps/meridian-seed/` have been
  retired.

---

## Priority 2 — High-Fidelity `.rpt` Conversion & AI Migration Bridge (Bounded)

Finish the narrow, high-leverage conversion and verification capabilities that make moving off `.rpt` effortless — then
stop expanding the format:

### Stage 1 — Bidirectional `rpt-kdl` & Lossless Corpus Proof *(Shipped)*

- Shipped `from_kdl_str`, `from_document`, `from_kdl_str_with_assets`, and `from_document_with_assets` in
  [`crates/rpt-kdl`](../../crates/rpt-kdl) (pure data, zero I/O, `unsafe_code = "forbid"`, WASM-safe).
- Verified across the entire committed `.rpt` corpus (`tests/fixtures/`, `tests/solstice/`): 100%
  parse cleanly, re-export to byte-identical KDL, preserve byte-identical extracted assets, and render identically on
  sampled offline reports.

### Stage 1B — Full Render-Fidelity `.rpt.kdl` Projection *(Shipped)*

- Projected all remaining render-affecting model fields in [`crates/rpt-kdl`](../../crates/rpt-kdl): complete
  `ChartDefinition` styling/axes/element-fonts/definition-refs (no wildcard skips), `Paragraph.indent` (including
  `line_spacing`) & `horizontal_alignment`, `TextRun.format` for embedded fields, `CrossTabDimension.period` &
  `CrossTabObject.grid_format`, `FormulaField.null_treatment`, `Group.hierarchical_options`, drawing-shape `w`/`h`,
  mixed-font paragraph inheritance, and `SummaryInfo` `created`/`last-saved` timestamps.
- Verified exact Page-IR equality (`orig_pages.pages == parsed_pages.pages`) across every valid `.rpt` file in the
  committed corpus in `kdl_corpus_roundtrip`.

### Stage 2 — Direct `.rpt.kdl` Loading & Closed-Loop AI Migration Workflows *(Shipped — Bridge Complete)*

- Shipped first-class `.rpt.kdl` / `.kdl` loading (with sibling sidecar asset hydration) across
  `ReportDocument::load` (`rpt-render`), `rpt-render` CLI, and `rpt-mcp`.
- Shipped `rpt migrate <input.rpt> -o <out.rpt.kdl>` in `apps/rpt-cli` with post-write disk round-trip verification
  (KDL idempotency + sidecar asset equality) and `--json` CI reporting.
- Shipped `get_migration_brief` in `apps/rpt-mcp` (single-call recursive migration specification: tables, joins,
  generated SQL, Add Command SQL, parameters, validated formulas, summaries, running totals, groups/sorts, layout
  inventory, charts, cross-tabs + measures, and subreport links) plus `FontSource::Dir` / `--font-dir <dir>` across
  `rpt-text`, `rpt-render`, `rpt-render` CLI, and `rpt-mcp` for reproducible corporate-font rendering in Linux/Docker
  CI.

---

## Priority 3 — Frictionless Adoption & v1.0 Readiness

- Keep static Linux/macOS/Windows release binaries and the minimal `scratch` Docker image zero-friction to drop into
  existing CI and container pipelines.
- Stabilize public Rust crate APIs (`rpt-reader`, `rpt-model`, `rpt-kdl`, `rpt-formula`, `rpt-render`) for `1.0` and
  publish cleanly once Priority 1 & Priority 2 milestones are met.
- Maintain clear, practical guides for the two primary workflows:
  [running legacy `.rpt` portfolios headless](../guides/headless-runtime.md) and
  [migrating `.rpt` estates off Crystal with verified parity](../guides/migrating-off-rpt.md) *(shipped)*.

---

## Architectural Guardrails

1. **Preserve the stored-vs-derived boundary:** `rpt-model` and `rpt-json` remain faithful to stored `.rpt` facts so L1
   decode regression baselines never drift. Derived migration summaries or analytics live strictly in consumers (`rpt`,
   `rpt-mcp`, `rpt-query`), never as stored fields on `rpt-model`.
2. **Keep the core WASM-safe and safe Rust:** `rpt-model`, `rpt-kdl`, `rpt-formula`, `rpt-layout`, and core renderers
   stay pure Rust with `unsafe_code = "forbid"` so CLI, server, container, and WebAssembly callers share one engine.
3. **Keep binary `.rpt` writing minimal:** Byte-level write hygiene (`anonymize`, `reencode`, `patch`) stays supported;
   full semantic binary `.rpt` authoring remains out of scope.

---

← [Solstice corpus requirements](solstice-corpus-requirements.md) · [The project](README.md) →
