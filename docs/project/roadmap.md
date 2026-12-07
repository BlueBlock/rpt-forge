# Roadmap

`rpt-forge` evolves along two complementary tracks that share one format-neutral engine
([`rpt-model`](../../crates/rpt-model) → `rpt-formula` → `rpt-data` → `rpt-layout` → `rpt-pages` → output backends):

- **Track A — Legacy `.rpt` Parity (Drop-in Runtime):** Keep closing remaining Crystal Reports SP40 decoding, formula,
  query, layout, chart, and cross-tab gaps so existing `.rpt` portfolios run unmodified anywhere (Linux, macOS, Windows,
  containers, and WebAssembly).
- **Track B — RPT-next Native Authoring & Visual Designer (`.rpt.kdl` / `.rptx`):** Provide an open, Git-friendly,
  AI- and UI-authorable report format compiled directly into `rpt-model`, giving teams a clean off-ramp from SAP Crystal
  Reports Designer without maintaining a second rendering engine.

```text
Legacy runtime:  .rpt      ──(rpt-reader)────▶ rpt-model ──▶ PDF / SVG / HTML / XLSX / CSV / Print
Migration:       .rpt      ──(rpt migrate)───▶ .rpt.kdl (+ assets/) or .rptx bundle
Native path:     .rpt.kdl  ──(rpt-kdl parse)─▶ rpt-model ──▶ PDF / SVG / HTML / XLSX / CSV / Print
                 .rptx                                  ▲
                                                        └── Live WASM / Desktop Visual Designer
```

---

## Track B — RPT-next (`.rpt.kdl` & `.rptx`)

Because `rpt-model` is already a pure-data, decoder-free IR and `rpt-kdl` already exports every stored fact losslessly
to human-readable KDL, authoring does not need to wait on synthesizing proprietary binary OLE2/CFB `.rpt` streams from
scratch.

### Two Packaging Modes, One Format

| Mode | Layout | Best For |
| --- | --- | --- |
| **Source mode (`.rpt.kdl`)** | Plain-text `report.rpt.kdl` + sibling `assets/` directory | Git version control, PR diffs, `git blame`, search/replace, CI linting, VS Code, and AI authoring |
| **Bundle mode (`.rptx`)** | Standard ZIP archive containing `report.kdl`, `assets/`, and optional saved-data / metadata | Single-file distribution, email, deployments, and double-click opening in `rpt-viewer` or a visual designer |

### Stage 1 — Bidirectional `rpt-kdl` & Lossless Corpus Round-Trip Proof

- Add the parsing half (`from_kdl_str` / `from_document` + in-memory asset resolution) to
  [`crates/rpt-kdl`](../../crates/rpt-kdl), keeping the crate pure data, no I/O, `unsafe_code = "forbid"`, and WASM-safe.
- Match the exporter's exhaustive-coverage discipline so adding a field or enum variant to `rpt-model` fails to compile
  until both KDL serialization and deserialization handle it.
- **Verification gate:** Round-trip every report in the test corpus (`.rpt` → `rpt_model::Report` → `rpt-kdl` →
  `rpt_model::Report`) and assert identical semantic models and identical rendered Page IR / PDF output.

### Stage 2 — First-Class Format Support, `.rptx` Bundles & Migration Tooling

- Finalize the deterministic `.rptx` ZIP bundle specification (`report.kdl`, `assets/`, optional saved-data snapshot, and
  format version header) with an in-memory, WASM-safe unpacker/packer.
- Teach `rpt-render` (`ReportDocument::load` and `rpt-render` CLI), `rpt-viewer`, and `rpt-mcp` to accept `.rpt`,
  `.rpt.kdl`, and `.rptx` interchangeably.
- Add `rpt migrate <input.rpt> -o <out.rpt.kdl|out.rptx>` in `apps/rpt-cli` for one-command off-ramping of legacy
  reports (with optional `--include-saved-data` when migrating offline reports).
- Add authoring and editing tools to `apps/rpt-mcp` (create/edit sections, objects, formulas, and queries; validate via
  `rpt-formula`; live-render previews) so AI assistants can author and maintain reports directly.

### Stage 3 — Cross-Platform Visual Band Designer (Retire Crystal UI)

- Expose a clean editing and live-preview session boundary over the WASM-safe core (`rpt-model` + `rpt-kdl` +
  `rpt-formula` diagnostics + `rpt-layout` + `rpt-render-svg` / `rpt-render-pdf`).
- Build a modern, cross-platform visual band designer (browser/WASM and/or desktop app) supporting:
  - Opening an existing `.rpt`, editing it visually, and saving directly to `.rpt.kdl` or `.rptx` — eliminating the
    need for SAP Crystal Reports Designer or Windows to maintain migrated reports.
  - Band/object drag-and-drop canvas, snapping guides, property inspector, and clean model-level undo/redo.
  - Live formula autocomplete, type-checking, and error diagnostics powered directly by `rpt-formula`.
  - Split-pane visual canvas + `.rpt.kdl` source view + real-engine WYSIWYG preview.

### Stage 4 — RPT-next v2 Extensions (Beyond Legacy `.rpt` Limits)

Only after Stages 1–3 achieve full parity and clean authoring, introduce opt-in, schema-versioned capabilities that
binary `.rpt` cannot represent cleanly:

- Human-friendly length units (`pt`, `mm`, `in`) in `.rpt.kdl` alongside raw twips.
- Native SVG and modern image assets without legacy WMF/EMF metafile wrappers.
- Responsive table/grid layout primitives, modern chart styling, and modern data source adapters (e.g., REST/Arrow).

### Architectural Guardrails

1. **Preserve the stored-vs-derived boundary:** `rpt-model` and `rpt-json` remain faithful to stored `.rpt` facts so L1
   decode regression baselines never drift. Any Stage 4 RPT-next-only extensions must live behind an explicit versioned
   extension boundary or frontend lowering pass rather than muddying `.rpt` decode parity.
2. **Keep the core WASM-safe:** `rpt-kdl` parsing, in-memory `.rptx` loading, formula validation, layout, and SVG/PDF
   rendering stay pure Rust with `unsafe_code = "forbid"`, so CLI, servers, desktop apps, and a browser designer share
   one engine.
3. **Binary `.rpt` writing stays optional:** Byte-level write hygiene (`rpt anonymize`, `rpt reencode`, `rpt patch`)
   remains supported. Full semantic `rpt-model` → binary `.rpt` TSLV lowering is retained only as an optional long-term
   compatibility goal for workflows that strictly require reopening edited files in SAP Crystal Reports Designer.

---

## Track A — Legacy `.rpt` Parity Priorities

Track A continues in parallel so organizations can adopt `rpt-forge` on day one without rewriting existing reports:

- **Visual & layout parity:** Close remaining chart/axis edge cases (OHLC stock ticks, scatter/gantt/weekly axis labels),
  multi-level N×M cross-tabs with `GridRowColumnValue` / `CurrentFieldValue` conditional cell formulas, and RTL BiDi
  reordering in `rpt-render-pdf`.
- **Data sources & queries:** Add pure-Rust MySQL/MariaDB (`rpt-db-mysql`), stored procedure execution routing from
  `QESession`, and remaining 2-field summaries (`WeightedAvg`, `Correlation`, `Covariance`) plus `SpecifiedOrder`
  grouping.
- **Extended rendering & rare records:** Dynamic `PictureObject.location_formula` resolution (opt-in), geographic
  `MapObject` rendering, and decode support for rare record families (OLAP grids, Alerts, Flash/Xcelsius, XML/XSLT
  export definitions) as clean-room probe fixtures become available.
- **Synthetic parity corpus:** Complete the 28-report [Solstice corpus](solstice-corpus-requirements.md) across L1–L4b
  CI gates and retire legacy Meridian fixtures.

---

← [Solstice corpus requirements](solstice-corpus-requirements.md) · **Back to the** [project index](README.md)
