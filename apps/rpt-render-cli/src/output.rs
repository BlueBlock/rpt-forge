//! Output: turning a paginated document into a file, directory, or stdout across all portable
//! backends (PDF, SVG, HTML, CSV, TSV, JSON rows, and XLSX).

use std::io::{IsTerminal, Write};
use std::path::Path;

use rpt_render_csv::{render_document_csv, render_document_json, CsvOptions, JsonOptions};
use rpt_render_svg::{
    render_document_html, render_document_svg, render_page_svg, HtmlOptions, SvgOptions,
};
use rpt_render_xlsx::{render_document_xlsx, XlsxMode, XlsxOptions};

use crate::applog::{Comp, Log};
use crate::error::RenderError;
use crate::Dest;

/// The output format `rpt-render` serializes the paginated document into.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OutputFormat {
    /// Portable Document Format (default; supports PDF/A and PDF/UA-1).
    Pdf,
    /// Scalable Vector Graphics (one `.svg` per page or a single `--page N`).
    Svg,
    /// Self-contained HTML5 document with embedded per-page SVGs.
    Html,
    /// Comma-separated values (tabular data-row oracle).
    Csv,
    /// Tab-separated values (tabular data-row oracle).
    Tsv,
    /// Structured JSON rows (tabular data-row oracle).
    JsonRows,
    /// Excel `.xlsx` workbook (formatted by default, or raw cells with `--data-only`).
    Xlsx,
}

impl OutputFormat {
    /// Parse a `--format` / `-f` value.
    pub(crate) fn parse(value: &str) -> Result<Self, String> {
        match value.trim().to_ascii_lowercase().as_str() {
            "pdf" => Ok(Self::Pdf),
            "svg" => Ok(Self::Svg),
            "html" => Ok(Self::Html),
            "csv" => Ok(Self::Csv),
            "tsv" => Ok(Self::Tsv),
            "json-rows" => Ok(Self::JsonRows),
            "xlsx" => Ok(Self::Xlsx),
            other => Err(format!(
                "--format expects one of pdf, svg, html, csv, tsv, json-rows, or xlsx; got {other:?}"
            )),
        }
    }

    /// Infer an output format from a destination file's extension when `--format` was omitted.
    ///
    /// Returns `Ok(None)` for paths without a recognized format extension (such as `out.dat` or
    /// extensionless paths), which fall back to PDF. Refuses `.png` explicitly so callers do not
    /// silently receive PDF bytes under a raster image extension.
    pub(crate) fn from_extension(path: &str) -> Result<Option<Self>, String> {
        let Some(ext) = Path::new(path)
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
        else {
            return Ok(None);
        };
        match ext.as_str() {
            "pdf" => Ok(Some(Self::Pdf)),
            "svg" => Ok(Some(Self::Svg)),
            "html" | "htm" => Ok(Some(Self::Html)),
            "csv" => Ok(Some(Self::Csv)),
            "tsv" => Ok(Some(Self::Tsv)),
            "json" => Ok(Some(Self::JsonRows)),
            "xlsx" => Ok(Some(Self::Xlsx)),
            "png" => Err(format!(
                "refusing to write {path:?}: raster PNG output is not supported. Use --format \
                 pdf, svg, html, csv, tsv, json-rows, or xlsx."
            )),
            _ => Ok(None),
        }
    }

    /// Short human-readable label for log lines and error messages.
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Pdf => "PDF",
            Self::Svg => "SVG",
            Self::Html => "HTML",
            Self::Csv => "CSV",
            Self::Tsv => "TSV",
            Self::JsonRows => "JSON rows",
            Self::Xlsx => "XLSX",
        }
    }

    /// Canonical file extension (without leading dot) for bursted output files.
    pub(crate) fn extension(self) -> &'static str {
        match self {
            Self::Pdf => "pdf",
            Self::Svg => "svg",
            Self::Html => "html",
            Self::Csv => "csv",
            Self::Tsv => "tsv",
            Self::JsonRows => "json",
            Self::Xlsx => "xlsx",
        }
    }
}

/// One inclusive 1-based page segment parsed from `--pages <spec>` (`N`, `A-B`, `A-`, or `-B`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PageSegment {
    /// A single 1-based page (`N`).
    Single(usize),
    /// An inclusive range (`start..=end`), where `None` means open-ended (`1` or `total_pages`).
    Range {
        start: Option<usize>,
        end: Option<usize>,
    },
}

/// A parsed `--pages <spec>` page selector (e.g. `1-5`, `1,3,5-8`, `2-`, `-4`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PageRangeSpec {
    raw: String,
    segments: Vec<PageSegment>,
}

impl PageRangeSpec {
    /// Parse a comma-separated 1-based page specification.
    pub(crate) fn parse(raw: &str) -> Result<Self, String> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err("--pages expects a 1-based page list or range (e.g. 1-5 or 1,3,7-)".into());
        }
        let mut segments = Vec::new();
        for token in trimmed.split(',') {
            let tok = token.trim();
            if tok.is_empty() {
                return Err(format!("--pages has an empty segment in {raw:?}"));
            }
            if let Some((lhs, rhs)) = tok.split_once('-') {
                let lhs = lhs.trim();
                let rhs = rhs.trim();
                if lhs.is_empty() && rhs.is_empty() {
                    return Err(format!("--pages range {tok:?} needs a start or end page"));
                }
                let start = if lhs.is_empty() {
                    None
                } else {
                    let n: usize = lhs
                        .parse()
                        .map_err(|_| format!("--pages expects positive integers, got {tok:?}"))?;
                    if n == 0 {
                        return Err("--pages is 1-based and cannot include page 0".into());
                    }
                    Some(n)
                };
                let end = if rhs.is_empty() {
                    None
                } else {
                    let n: usize = rhs
                        .parse()
                        .map_err(|_| format!("--pages expects positive integers, got {tok:?}"))?;
                    if n == 0 {
                        return Err("--pages is 1-based and cannot include page 0".into());
                    }
                    Some(n)
                };
                if let (Some(a), Some(b)) = (start, end) {
                    if a > b {
                        return Err(format!(
                            "--pages range {tok:?} has start {a} greater than end {b}"
                        ));
                    }
                }
                segments.push(PageSegment::Range { start, end });
            } else {
                let n: usize = tok
                    .parse()
                    .map_err(|_| format!("--pages expects positive integers, got {tok:?}"))?;
                if n == 0 {
                    return Err("--pages is 1-based and cannot include page 0".into());
                }
                segments.push(PageSegment::Single(n));
            }
        }
        Ok(Self {
            raw: trimmed.to_string(),
            segments,
        })
    }

    /// Resolve this specification against a document with `total_pages` pages into sorted,
    /// deduplicated 1-based page numbers.
    pub(crate) fn resolve(&self, total_pages: usize) -> Result<Vec<usize>, String> {
        if total_pages == 0 {
            return Err(format!(
                "--pages {} selected no pages (report rendered 0 pages)",
                self.raw
            ));
        }
        let mut selected = std::collections::BTreeSet::new();
        for &seg in &self.segments {
            match seg {
                PageSegment::Single(p) => {
                    if p > total_pages {
                        return Err(format!(
                            "--pages {} out of range: page {p} exceeds rendered page count ({total_pages})",
                            self.raw
                        ));
                    }
                    selected.insert(p);
                }
                PageSegment::Range { start, end } => {
                    let a = start.unwrap_or(1);
                    let b = end.unwrap_or(total_pages);
                    if a > total_pages {
                        return Err(format!(
                            "--pages {} out of range: start page {a} exceeds rendered page count ({total_pages})",
                            self.raw
                        ));
                    }
                    let clamped_b = b.min(total_pages);
                    for p in a..=clamped_b {
                        selected.insert(p);
                    }
                }
            }
        }
        if selected.is_empty() {
            return Err(format!(
                "--pages {} selected no pages (report rendered {total_pages} page(s))",
                self.raw
            ));
        }
        Ok(selected.into_iter().collect())
    }
}

/// Convert a Group-1 key value into a filesystem-safe, traversal-proof ASCII filename stem.
pub(crate) fn burst_slug(key: &rpt_formula::eval::Value) -> String {
    let raw = key.to_text_default().unwrap_or_default();
    let mut slug = String::with_capacity(raw.len().min(48));
    let mut last_sep = false;
    for ch in raw.chars() {
        if slug.len() >= 48 {
            break;
        }
        if ch.is_ascii_alphanumeric() || ch == '-' {
            slug.push(ch);
            last_sep = false;
        } else if !last_sep && !slug.is_empty() {
            slug.push('_');
            last_sep = true;
        }
    }
    let trimmed = slug.trim_matches(['_', '-']);
    if trimmed.is_empty() {
        "group".to_string()
    } else {
        trimmed.to_string()
    }
}

/// Format-specific output controls shared between `main` and `write_output`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct OutputOptions {
    pub(crate) format: OutputFormat,
    /// Optional 1-based page number for `OutputFormat::Svg`.
    pub(crate) page: Option<usize>,
    /// For `OutputFormat::Xlsx`, emit raw unstyled data cells (`XlsxMode::DataOnly`).
    pub(crate) data_only: bool,
}

/// Write the paginated document to the destination in the requested format.
pub(crate) fn write_output(
    dest: &Dest,
    doc: &rpt_pages::PagedDocument,
    pdf_opts: &rpt_render::PdfOptions,
    out_opts: &OutputOptions,
    log: &Log,
) -> Result<(), RenderError> {
    match out_opts.format {
        OutputFormat::Pdf => {
            // The fallible entry point, not the backend seam: a resource krilla will not embed, or
            // an unmet archival requirement, should fail the command with the cause rather than
            // write a document that reports it on a page.
            let pdf = rpt_render::try_render_document(doc, pdf_opts).map_err(backend_error)?;
            let kind = match pdf_opts.conformance {
                rpt_render::Conformance::None => "PDF",
                other => other.as_str(),
            };
            write_binary(dest, &pdf, kind, log)
        }
        OutputFormat::Xlsx => {
            let opts = XlsxOptions {
                mode: if out_opts.data_only {
                    XlsxMode::DataOnly
                } else {
                    XlsxMode::Formatted
                },
                ..XlsxOptions::default()
            };
            let bytes = render_document_xlsx(doc, &opts);
            let kind = if out_opts.data_only {
                "XLSX data-only"
            } else {
                "XLSX"
            };
            write_binary(dest, &bytes, kind, log)
        }
        OutputFormat::Csv => {
            let text = render_document_csv(doc, &CsvOptions::default());
            write_text(dest, &text, "CSV", log)
        }
        OutputFormat::Tsv => {
            let text = render_document_csv(doc, &CsvOptions::tsv());
            write_text(dest, &text, "TSV", log)
        }
        OutputFormat::JsonRows => {
            let text = render_document_json(doc, &JsonOptions::default());
            write_text(dest, &text, "JSON rows", log)
        }
        OutputFormat::Html => {
            let html = render_document_html(doc, &HtmlOptions::default());
            write_text(dest, &html, "HTML", log)
        }
        OutputFormat::Svg => write_svg(dest, doc, out_opts.page, log),
    }
}

fn write_svg(
    dest: &Dest,
    doc: &rpt_pages::PagedDocument,
    page: Option<usize>,
    log: &Log,
) -> Result<(), RenderError> {
    let page_count = doc.pages.len();
    if let Some(p) = page {
        if p == 0 || p > page_count {
            return Err(RenderError::Output(format!(
                "--page {p} out of range (report rendered {page_count} page(s))"
            )));
        }
        let svg = render_page_svg(&doc.pages[p - 1], &doc.assets, &SvgOptions::default());
        return write_text(dest, &svg, "SVG", log);
    }

    match dest {
        Dest::File(path) if !has_svg_extension(path) => {
            let dir = Path::new(path);
            std::fs::create_dir_all(dir)
                .map_err(|e| RenderError::Io(format!("cannot create directory {path:?}"), e))?;
            let svgs = render_document_svg(doc, &SvgOptions::default());
            let mut total_bytes = 0usize;
            for (idx, svg) in svgs.iter().enumerate() {
                let file = dir.join(format!("page-{:03}.svg", idx + 1));
                std::fs::write(&file, svg.as_bytes()).map_err(|e| {
                    RenderError::Io(format!("cannot write {:?}", file.display()), e)
                })?;
                total_bytes += svg.len();
            }
            log.info(
                Comp::Render,
                format!(
                    "wrote {} SVG page(s) to {path} ({total_bytes} bytes total)",
                    svgs.len()
                ),
            );
            Ok(())
        }
        Dest::File(_) | Dest::Stdout => {
            if page_count > 1 {
                return Err(RenderError::Output(format!(
                    "report rendered {page_count} pages; pass --page <1..={page_count}> to write \
                     one SVG page, or pass a directory path (without .svg, e.g. -o svgs/) to \
                     write page-001.svg..page-{page_count:03}.svg"
                )));
            }
            let svg = doc
                .pages
                .first()
                .map(|p| render_page_svg(p, &doc.assets, &SvgOptions::default()))
                .unwrap_or_default();
            write_text(dest, &svg, "SVG", log)
        }
    }
}

fn has_svg_extension(path: &str) -> bool {
    Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("svg"))
}

/// The backend's failure as the CLI's error.
///
/// A conformance failure gets its own variant rather than a flattened string: it carries one message
/// per unmet requirement, and those belong on their own lines beneath the error the way a driver's
/// hint does — a single `; `-joined line is unreadable once a document misses more than one.
fn backend_error(err: rpt_render::PdfError) -> RenderError {
    match err {
        rpt_render::PdfError::Conformance { level, reasons } => RenderError::Conformance {
            hint: conformance_hint(level, &reasons),
            level,
            unmet: reasons.len(),
        },
        other => RenderError::Output(other.to_string()),
    }
}

/// The lines printed beneath a conformance failure: every unmet requirement, then the note that
/// makes the level's own peculiarity legible — for a tagging level, which flag supplies each thing
/// the report does not state; for PDF/A-1b, that the two things it alone forbids are legal at the
/// later levels, so a report that fails `--pdfa 1b` and passes `--pdfa 2b` reads as the standards
/// differing rather than a bug.
fn conformance_hint(level: rpt_render::Conformance, reasons: &[String]) -> String {
    let mut out = String::new();
    for r in reasons {
        out.push_str(&format!("  - {r}\n"));
    }
    // The backend names each missing fact in its own API's terms, because it has no command line.
    // Translate once, here, into the flags that supply them.
    if level.requires_tagging() {
        out.push_str(
            "A .rpt does not state all of this, so it has to be supplied: --lang <tag> for the \
             document's natural language, --title <text> for its title, and --alt <Object>=<text> \
             for each figure named above (repeatable; an empty text marks a purely decorative \
             graphic). Drop the conformance flag and pass --tagged for a structure tree that claims \
             nothing and needs none of it.\n",
        );
    }
    if level == rpt_render::Conformance::PdfA1b {
        out.push_str(
            "PDF/A-1b is PDF 1.4: it forbids transparency and 16-bit images outright, both of which \
             PDF/A-2b and -3b allow. If the report legitimately uses either, export against \
             --pdfa 2b.",
        );
    }
    out.trim_end().to_string()
}

/// Write binary bytes (PDF or XLSX) to a file or piped stdout; refuse writing binary to an
/// interactive terminal.
fn write_binary(dest: &Dest, bytes: &[u8], kind: &str, log: &Log) -> Result<(), RenderError> {
    match dest {
        Dest::File(path) => {
            std::fs::write(path, bytes)
                .map_err(|e| RenderError::Io(format!("cannot write {path:?}"), e))?;
            log.info(
                Comp::Render,
                format!("wrote {path} ({kind}, {} bytes)", bytes.len()),
            );
            Ok(())
        }
        Dest::Stdout => {
            if std::io::stdout().is_terminal() {
                return Err(RenderError::Output(format!(
                    "refusing to write binary {kind} to a terminal; redirect to a file or use -o <path>"
                )));
            }
            std::io::stdout()
                .write_all(bytes)
                .map_err(|e| RenderError::Io("cannot write to stdout".to_string(), e))
        }
    }
}

/// Write UTF-8 text output (SVG, HTML, CSV, TSV, JSON rows) to a file or stdout.
fn write_text(dest: &Dest, text: &str, kind: &str, log: &Log) -> Result<(), RenderError> {
    match dest {
        Dest::File(path) => {
            std::fs::write(path, text.as_bytes())
                .map_err(|e| RenderError::Io(format!("cannot write {path:?}"), e))?;
            log.info(
                Comp::Render,
                format!("wrote {path} ({kind}, {} bytes)", text.len()),
            );
            Ok(())
        }
        Dest::Stdout => std::io::stdout()
            .write_all(text.as_bytes())
            .map_err(|e| RenderError::Io("cannot write to stdout".to_string(), e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rpt_render::{Conformance, PdfError};

    /// A conformance failure becomes its own error, not an opaque output string: the message counts
    /// the unmet requirements and the hint lists each on its own line, so a document missing several
    /// is readable.
    #[test]
    fn a_conformance_failure_lists_every_unmet_requirement() {
        let err = backend_error(PdfError::Conformance {
            level: Conformance::PdfA2b,
            reasons: vec![
                "the first thing".to_string(),
                "the second thing".to_string(),
            ],
        });
        let RenderError::Conformance { level, unmet, .. } = &err else {
            panic!("expected a conformance error, got {err:?}");
        };
        assert_eq!(*level, Conformance::PdfA2b);
        assert_eq!(*unmet, 2);

        let msg = err.to_string();
        assert!(msg.contains("PDF/A-2B") && msg.contains('2'), "{msg}");
        assert!(
            msg.contains("no file written"),
            "the message must say nothing was written: {msg}"
        );

        let hint = err.hint().expect("the reasons ride in the hint");
        assert_eq!(
            hint.lines().count(),
            2,
            "one line per unmet requirement: {hint}"
        );
        assert!(
            hint.contains("- the first thing") && hint.contains("- the second thing"),
            "{hint}"
        );
    }

    /// Failing at PDF/A-1b is the standard being older, not the renderer being broken, so that level
    /// alone explains itself and points at the level that permits what it forbids.
    #[test]
    fn the_1b_failure_explains_that_2b_allows_what_1b_forbids() {
        let one_b = conformance_hint(
            Conformance::PdfA1b,
            &["the document paints with transparency".to_string()],
        );
        assert!(
            one_b.contains("--pdfa 2b") && one_b.contains("transparency"),
            "{one_b}"
        );

        // The later levels forbid nothing peculiar to themselves, so they get no such note.
        for level in [Conformance::PdfA2b, Conformance::PdfA3b] {
            let hint = conformance_hint(level, &["something".to_string()]);
            assert!(!hint.contains("--pdfa 2b"), "{level}: {hint}");
        }
    }

    /// A tagging level's refusal is written in the backend's API terms, because the backend has no
    /// command line. The hint translates it: every unmet requirement, then the flag that supplies
    /// each — and the way out for a caller who wanted a structure tree rather than a claim.
    #[test]
    fn a_tagging_refusal_names_the_flags_that_supply_what_is_missing() {
        let hint = conformance_hint(
            Conformance::PdfUa1,
            &[
                "the document declares no natural language (PdfOptions::semantics.language)"
                    .to_string(),
                "the figure \"Chart1\" has no alternate text describing it".to_string(),
            ],
        );
        assert!(
            hint.contains("- the document declares no natural language"),
            "{hint}"
        );
        assert!(
            hint.contains("Chart1"),
            "the figure to describe stays named: {hint}"
        );
        for flag in ["--lang", "--title", "--alt", "--tagged"] {
            assert!(hint.contains(flag), "{flag} missing from: {hint}");
        }
    }

    /// The archival level-B standards need none of that, so their failure says nothing about it.
    #[test]
    fn an_archival_refusal_does_not_mention_the_tagging_flags() {
        let hint = conformance_hint(Conformance::PdfA2b, &["something".to_string()]);
        assert!(
            !hint.contains("--lang") && !hint.contains("--alt"),
            "{hint}"
        );
    }

    /// Every other backend failure keeps its existing shape — an output error carrying the cause.
    #[test]
    fn other_backend_failures_stay_output_errors() {
        let err = backend_error(PdfError::Font("no outline table".to_string()));
        assert!(matches!(err, RenderError::Output(_)), "{err:?}");
        assert!(err.to_string().contains("no outline table"));
        assert_eq!(err.hint(), None);
    }
}
