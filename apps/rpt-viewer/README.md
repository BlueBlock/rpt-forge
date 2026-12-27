# rpt-viewer

Interactive native Windows desktop viewer for Crystal Reports (`.rpt` / `.rpt.kdl`) files, backed directly by the `rpt-forge` render
pipeline and Win32 GDI (`rpt-render-winprint`).

- **Zero SAP runtime / zero .NET:** single native Win32 Rust executable (`rpt-viewer.exe`), HiDPI Per-Monitor-Aware v2,
  dark chrome UI.
- **Full interactive navigation:** page thumbnails, Crystal-style Group Tree outline, click-to-inspect object panel,
  Fit Width / Fit Page / `25%–400%` zoom, live Find bar with match navigation, and drag-and-drop `.rpt` loading.
- **Native printing & live Print Preview:** Chrome/Acrobat-style Print Preview overlay with printer selection,
  All / Current / Range page selection, copies, 1-Up / 2-Up spreads, grayscale simulation, margin guides, and native
  Win32 GDI print spooling.
- **Multi-format export:** one-click export from the toolbar to **PDF**, **SVG**, **HTML**, **CSV**, **JSON**, and
  **Excel (`.xlsx`)**.
- **Headless CLI modes:** `--export-pdf` and `--print` run without opening a GUI window (useful for scripts and CI).

## Build

```sh
cargo build --release -p rpt-viewer
```

The binary lands at `target/release/rpt-viewer.exe` on Windows. On Linux and macOS the crate builds with cross-platform
state/CLI support (`--export-pdf` works everywhere), while the interactive Win32 window and `--print` require Windows.

## Usage

```sh
# Launch interactively (welcome screen if no file is given)
rpt-viewer report.rpt

# Open at a specific page, zoom level, and search highlight
rpt-viewer report.rpt --page 3 --zoom 125 --find "Total"

# Supply report parameters and locale
rpt-viewer report.rpt -p Region=West -p Year=2026 --locale de-DE

# Headless PDF export or direct Windows print
rpt-viewer report.rpt --export-pdf out.pdf
rpt-viewer report.rpt --print --printer "Microsoft Print to PDF"
```

### CLI Options

| Flag | Description |
| --- | --- |
| `--page <N>` | Start on 1-based page `N` (default: `1`) |
| `--zoom <PCT>` | Initial zoom percentage `25..400` (default: fit width) |
| `--find <TEXT>` | Highlight and jump to matching text |
| `--export-pdf <PATH>` | Export to PDF and exit without opening a window |
| `--print` | Print to Windows printer and exit |
| `--printer <NAME>` | Target Windows printer name (default: system default) |
| `-p, --param K=V` | Set report parameter `K` to `V` (repeatable) |
| `--locale <TAG>` | Render locale (e.g. `en-US`, `de-DE`) |
| `--system-fonts` | Use installed OS fonts for layout and PDF export |
| `--font-dir <DIR>` | Load `.ttf`/`.otf` fonts from `DIR` (plus bundled fallback; mutually exclusive with `--system-fonts`) |
| `-h, --help` | Show CLI help and shortcut reference |
| `-V, --version` | Show version and exit |

## Keyboard Shortcuts

| Shortcut | Action |
| --- | --- |
| `Ctrl+O` | Open `.rpt` or `.rpt.kdl` file (or drag & drop onto window) |
| `Ctrl+S` | Export to PDF (Save As dialog) |
| `Ctrl+P` | Open interactive Print Preview |
| `Ctrl+F` | Focus Find bar |
| `F3` / `Shift+F3` | Next / previous search match |
| `Ctrl+C` | Copy selected object text to clipboard |
| `Ctrl+B` | Toggle navigation sidebar (Pages / Outline / Inspect) |
| `F1` | Toggle keyboard shortcuts help overlay |
| `PgDn` / `PgUp` / `Right` / `Left` / `N` / `P` | Next / previous page |
| `Home` / `End` | First / last page |
| `Ctrl++` / `Ctrl+-` / `Ctrl+0` | Zoom in / zoom out / `100%` |
| `Ctrl+1` / `Ctrl+2` | Fit Width / Fit Page |
| `Esc` | Close active overlay/menu, or exit viewer |

## Security & Stewardship

See [SECURITY.md](https://github.com/BlueBlock/rpt-forge/blob/main/SECURITY.md#ownership--supply-chain-stewardship) for vulnerability reporting and my ownership & supply-chain stewardship commitments (not for sale, public notice before maintainer changes, CI-attested releases, and SSH-signed commits/tags).
