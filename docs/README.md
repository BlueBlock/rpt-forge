# rpt-forge documentation

Five sets of pages, one per domain, plus application guides. Each domain has its own index and reading order, and every
page links to the next one in **its own** domain — so pick the domain you need and read it through. Taken in the order
below, the five domains cover the full architecture front to back.

| Domain                                          | What it covers                                                                                                                                      | Read it if                                                                 |
|-------------------------------------------------|-----------------------------------------------------------------------------------------------------------------------------------------------------|----------------------------------------------------------------------------|
| [**format/**](format/README.md)                 | The `.rpt` binary format: container, cipher, record tree, saved data, record catalog, endianness. Programming-language-agnostic.                    | You want to know what is in the file — whatever language you read it with. |
| [**reader/**](reader/README.md)                 | The `rpt-reader` crate and the `rpt` binary: the typed report model, what the decoder supports, the CLI, and the library API.                       | You are inspecting or exporting reports with rpt-forge.                    |
| [**rendering/**](rendering/README.md)           | The render pipeline: data → layout → Page IR → output backends (PDF, SVG/HTML, XLSX, CSV/TSV/JSON, Win32 print), API, `rpt-render` CLI, and tests. | You are rendering reports or working on the pipeline.                      |
| [**formula-engine/**](formula-engine/README.md) | The `rpt-formula` crate: the Crystal/Basic formula language, its VM, its builtins, UFL/host functions, and its validator.                           | You are evaluating, validating, or extending formulas.                     |
| [**guides/**](guides/README.md)                 | Practical end-to-end playbooks: running `.rpt` headless in Linux/Docker CI and migrating `.rpt` estates off Crystal with verified parity.            | You want step-by-step operational or migration workflows.                  |
| [**project/**](project/README.md)               | rpt-forge itself: the 32-member workspace map, boundaries, building, testing, releasing, and the mission & roadmap.                                  | You are working on rpt-forge rather than with it.                          |

## Applications

- **[`rpt` CLI](reader/03-cli.md)** (`apps/rpt-cli`) — inspect, validate formulas, extract SQL, export JSON/KDL, convert to verified `.rpt.kdl` (`migrate`), and perform byte-level write hygiene (`anonymize`, `reencode`, `patch`).
- **[`rpt-render` CLI](rendering/08-cli.md)** (`apps/rpt-render-cli`) — headless renderer (`.rpt` or `.rpt.kdl`) to paginated, archival (`--pdfa`), and accessible (`--pdfua`) PDF from saved data, live databases, or XML/XSD datasets, with `--font-dir` for pinned fonts.
- **[`rpt-viewer`](../apps/rpt-viewer/README.md)** (`apps/rpt-viewer`) — native Windows desktop viewer with Win32 GDI rendering, thumbnails, group-tree outline, object inspector, live search, print preview, and multi-format export (PDF, SVG, HTML, CSV, JSON, XLSX).
- **[`rpt-mcp`](../apps/rpt-mcp/README.md)** (`apps/rpt-mcp`) — pure-Rust stdio MCP server exposing 19 tools for AI assistants (supporting both `.rpt` and `.rpt.kdl`).

---

**Start here:** [The `.rpt` format](format/README.md) →
