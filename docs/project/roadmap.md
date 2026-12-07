# Roadmap

`rpt-forge` evolves along two complementary tracks that share one format-neutral engine
([`rpt-model`](../../crates/rpt-model) → `rpt-formula` → `rpt-data` → `rpt-layout` → `rpt-pages` → output backends):

- **Track A — Legacy `.rpt` Parity (Primary Focus):** Keep closing remaining Crystal Reports SP40 decoding, formula,
  query, layout, chart, and cross-tab gaps so existing `.rpt` portfolios run unmodified anywhere (Linux, macOS, Windows,
  containers, and WebAssembly).
- **Track B — RPT-next Native Authoring (`.rpt.kdl`, Disciplined Exit Ramp):** Build an open, Git-friendly, AI- and
  UI-authorable source format directly on `rpt-model` and `rpt-kdl` so organizations running legacy `.rpt` files have a
  clean off-ramp off SAP Crystal Reports Designer when they need to edit a report — without maintaining a second
  rendering engine or distracting from Track A.

```text
Legacy runtime:  .rpt      ──(rpt-reader)────▶ rpt-model ──▶ PDF / SVG / HTML / XLSX / CSV / Print
Migration:       .rpt      ──(rpt kdl)───────▶ .rpt.kdl (+ assets/)
Native path:     .rpt.kdl  ──(rpt-kdl parse)─▶ rpt-model ──▶ PDF / SVG / HTML / XLSX / CSV / Print
                                                        ▲
                                                        └── Future: .rptx bundle & Visual Designer
```

---

## Track A — Legacy `.rpt` Parity Priorities (Primary Focus)

Track A is the core moat of `rpt-forge` — enabling zero-rewrite adoption for existing Crystal Reports portfolios:

- **Visual & layout parity:** Close remaining chart/axis edge cases (OHLC stock ticks, scatter/gantt/weekly axis labels),
  multi-level N×M cross-tabs with `GridRowColumnValue` / `CurrentFieldValue` conditional cell formulas, and RTL BiDi
  reordering in `rpt-render-pdf`.
- **Synthetic parity corpus:** Complete the 28-report [Solstice corpus](solstice-corpus-requirements.md) across L1–L4b
  CI gates and retire legacy Meridian fixtures.
- **Data sources & queries:** Add pure-Rust MySQL/MariaDB (`rpt-db-mysql`), stored procedure execution routing from
  `QESession`, and remaining 2-field summaries (`WeightedAvg`, `Correlation`, `Covariance`) plus `SpecifiedOrder`
  grouping.
- **Extended rendering & rare records:** Dynamic `PictureObject.location_formula` resolution (opt-in), geographic
  `MapObject` rendering, and decode support for rare record families (OLAP grids, Alerts, Flash/Xcelsius, XML/XSLT
  export definitions) as clean-room probe fixtures become available.

---

## Track B — RPT-next (`.rpt.kdl`) Exit Ramp & Authoring

Because `rpt-model` is already a pure-data, decoder-free IR and `rpt-kdl` is now bidirectional, authoring does not need
to wait on synthesizing proprietary binary OLE2/CFB `.rpt` streams from scratch. Stages are deliberately gated so heavy
UI or packaging work never stalls Track A.

### Stage 1 — Bidirectional `rpt-kdl` & Lossless Corpus Proof *(Shipped)*

- Shipped `from_kdl_str`, `from_document`, `from_kdl_str_with_assets`, and `from_document_with_assets` in
  [`crates/rpt-kdl`](../../crates/rpt-kdl) (pure data, zero I/O, `unsafe_code = "forbid"`, WASM-safe).
- Verified across the entire committed `.rpt` corpus (`tests/fixtures/`, `tests/meridian/`, `tests/solstice/`): 100%
  parse cleanly, re-export to byte-identical KDL, preserve byte-identical extracted assets, and render identically on
  sampled offline reports.

### Stage 1B — Full Render-Fidelity KDL Projection *(Near-Term)*

- Project the remaining render-affecting fields currently skipped by `rpt-kdl` export: extended `ChartDefinition`
  styling/axis properties (bar orientation, axis bounds/number formats, data-point labels, legend layout),
  `Paragraph.indent` / `horizontal_alignment`, and `CrossTabObject.grid_format`.
- Expand render-equivalence verification across chart- and cross-tab-heavy corpus reports so migrating a `.rpt` to
  `.rpt.kdl` loses zero visual fidelity.

### Stage 2A — First-Class `.rpt.kdl` Loading Across CLI, Viewer & MCP *(Near-Term, Lightweight)*

- Teach `rpt-render` (`ReportDocument::load` and `rpt-render` CLI), `rpt-viewer`, and `rpt-mcp` to load `.rpt.kdl`
  (with sibling sidecar assets) alongside `.rpt`.
- Add a clean `rpt migrate <input.rpt> -o <out.rpt.kdl>` command in `apps/rpt-cli` and lightweight editing tools in
  `apps/rpt-mcp` so developers, CI, test fixtures, and AI assistants can author and tweak reports directly.

### Stage 2B — Single-File `.rptx` ZIP Bundle *(Deferred Until User Demand)*

- Package `report.kdl` + `assets/` (+ optional saved data) into a deterministic single-file `.rptx` ZIP archive when
  non-technical end users need email/double-click distribution rather than Git-friendly source directories.

### Stage 3 — Cross-Platform Visual Band Designer *(Gated on Track A Parity & User Pull)*

- Only after Track A parity, the Solstice corpus, and `.rpt.kdl` runtime fidelity are rock-solid, expose an editing +
  live-preview session over the WASM-safe core (`rpt-model` + `rpt-kdl` + `rpt-formula` diagnostics + `rpt-layout` +
  `rpt-render-svg`/`pdf`) and build a clean visual band designer so migrated reports never require SAP Crystal Reports
  Designer again.

### Stage 4 — RPT-next v2 Extensions *(Deferred — Scope-Guarded)*

- Only consider opt-in, schema-versioned extensions beyond Crystal's legacy binary schema (e.g., human-friendly units,
  native SVG assets, modern data connectors) when they solve concrete pain points for migrated Crystal users — never at
  the expense of `.rpt` layout parity or clean engine boundaries.

### Architectural Guardrails

1. **Preserve the stored-vs-derived boundary:** `rpt-model` and `rpt-json` remain faithful to stored `.rpt` facts so L1
   decode regression baselines never drift. Any future v2 extensions must stay behind an explicit versioned extension
   boundary or frontend lowering pass.
2. **Keep the core WASM-safe:** `rpt-kdl` parsing, formula validation, layout, and SVG/PDF rendering stay pure Rust with
   `unsafe_code = "forbid"`, so CLI, servers, desktop apps, and any future browser designer share one engine.
3. **Binary `.rpt` writing stays optional:** Byte-level write hygiene (`rpt anonymize`, `rpt reencode`, `rpt patch`)
   remains supported. Full semantic `rpt-model` → binary `.rpt` TSLV lowering is retained only as an optional long-term
   compatibility goal for workflows that strictly require reopening edited files in SAP Crystal Reports Designer.

---

← [Solstice corpus requirements](solstice-corpus-requirements.md) · **Back to the** [project index](README.md)
