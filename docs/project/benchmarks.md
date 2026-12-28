# Performance Benchmarks & Large-Tier Profiling

This page records real `--release` measurements for `rpt-render` on the **Solstice `R07` Operations Manifest** stress
report (`tests/solstice/reports/generation/07_operations_manifest.rpt` — 16-table join with aliased `dispatch_site` /
`target_site` foreign keys and 5 nested groups) across `small` and `large` tiers, alongside **persistent JSON-lines
worker (`--worker`)** batch throughput.

All measurements below were captured with `cargo build --release -p solstice-seed -p rpt-render-cli` using bundled
Liberation/DejaVu fonts (`FontSource::Bundled`, deterministic across machines) on a single thread.

---

## 1. Solstice `R07` — `small` vs. `large` Tier (~1M Rows)

| Metric | `small` tier (`10k` rows) | `large` tier (`1M` rows) | `v1.2.0` `large` baseline (pre-pushdown / `BTreeMap` `Row`) |
| --- | ---: | ---: | ---: |
| `telemetry_event` rows fetched (16-table SQLite join) | 1,138 | 121,394 | 1,000,951 |
| Rows kept after local record selection | 1,138 | 121,394 | 121,394 |
| Rendered pages (Landscape) | 8 | 348 | 348 |
| SQLite query fetch time | 5 ms | 751 ms | 6,642 ms |
| Total pipeline + layout + PDF (`done:` timer) | 47 ms | 3,876 ms | 11,274 ms |
| Process wall-clock time (cold start → exit) | 68 ms | 3,960 ms | 13,844 ms |
| Peak RSS memory (`PeakWorkingSetSize`) | 23.8 MB | **255.6 MB** | 4,500.3 MB |
| Output PDF size (full document) | 110 KB | 4.40 MB | 4.40 MB |
| `--pages 1-5` preview wall-clock / PDF size | 52 ms / 85.0 KB | 3,124 ms / 94.7 KB | 12,631 ms / 94.7 KB |

### Key Takeaways & Memory Tuning Guidance
- **17.6× lower peak RSS and 3.5× faster end-to-end on `large` tier:** Pushing Crystal's `Date(2023, 10, 1)`
  constructor into SQL `WHERE` cut the 16-table SQLite fetch from `1,000,951` rows (`6.64 s`) to `121,394` rows
  (`751 ms`), and schema-shared `Row` storage (`Arc<RowSchema>` + flat `Arc<[Value]>` with zero-clone owned cell
  conversion) cut peak RSS from **`4,500.3 MB` → `255.6 MB`** (`-94.3%`) while rendering all 348 Landscape pages in
  **`3.96 s`** — fitting comfortably inside a 512 MB container.
- **Unpushed 1M-row fallback headroom:** Even when forcing a non-SQL-pushable selection so all `1,000,951` × 17-column
  joined rows materialize in memory before local filtering, `RowSchema` alone drops peak RSS from `4,500.3 MB` →
  **`1,303.2 MB`** (`3.45×` less RAM) and query fetch time from `6,642 ms` → **`3,651 ms`** (`1.82×` faster). For
  workloads exceeding ~100k rows with non-pushable formulas, pushing filter predicates into a SQL view, stored
  procedure, or translatable `--selection` clause avoids materializing discarded rows altogether.
- **Preview slicing (`--pages 1-5`):** Cuts output PDF size from `4.40 MB` → `94.7 KB` and skips PDF serialization for
  the remaining 343 pages (saving ~840 ms on `large` tier).

### Reproducing the `R07` Benchmark

```sh
cargo build --release -p solstice-seed -p rpt-render-cli

# Generate a local SQLite database at small or large tier (~1M telemetry_event rows)
./target/release/solstice-seed --tier large --dialect sqlite --out solstice_large.sql
sqlite3 solstice_large.db < solstice_large.sql

# Render full PDF and 5-page preview
RPT_DB_URL=sqlite:///$(pwd)/solstice_large.db AS_OF_UNIX=1700000000 \
  ./target/release/rpt-render tests/solstice/reports/generation/07_operations_manifest.rpt --db -o r07_large.pdf

RPT_DB_URL=sqlite:///$(pwd)/solstice_large.db AS_OF_UNIX=1700000000 \
  ./target/release/rpt-render tests/solstice/reports/generation/07_operations_manifest.rpt --db --pages 1-5 -o r07_p1_5.pdf
```

---

## 2. Persistent Batch Worker (`rpt-render --worker`) vs. Per-Process Spawns

Measured across **50 sequential renders** of `tests/fixtures/reports/benbrahim777/Top5USAsubCanada.rpt` (`--saved`,
2-page PDF with chart + saved-data subreport):

| Mode | Total (50 PDFs) | Average / PDF | Warm Avg / PDF | Speedup |
| --- | ---: | ---: | ---: | ---: |
| One `rpt-render` process per report | 1,224 ms | 24.5 ms | 24.5 ms | 1.00× |
| Persistent `rpt-render --worker` (JSON-lines) | 472 ms | 9.4 ms | **8.5 ms** (~118 PDFs/s) | **2.59×** |

Because `--worker` loads `CosmicLayout` (font scanning + metrics cache) once at startup and caches decoded `.rpt` /
`.rpt.kdl` templates by `(path, mtime, size)`, the speedup grows further when `--system-fonts` or `--font-dir` loads
large corporate font directories.

### Reproducing the Worker Benchmark

```sh
# Feed one JSON request per line on stdin; read one JSON status line per job on stdout
printf '{"id":1,"input":"report.rpt","output":"out1.pdf","mode":"saved"}\n' \
  | ./target/release/rpt-render --worker -q
```

---

← [Roadmap](roadmap.md) · [The `rpt-render` CLI](../rendering/08-cli.md) →
