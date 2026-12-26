//! Report export (`export_report`), multi-format rendering (`render_report`), and safe
//! roundtrip-verified anonymization (`anonymize_report`).

use std::path::Path;

use rpt_data::{normalize_param_name, Parameters};
use rpt_reader::{error_chain, Rpt};
use rpt_render::{render_with, try_render_document, Locale, PdfOptions, RenderOptions};
use rpt_render_csv::{render_document_csv, render_document_json, CsvOptions, JsonOptions};
use rpt_render_svg::{
    render_document_html, render_document_svg, render_page_svg, HtmlOptions, SvgOptions,
};
use rpt_render_xlsx::{render_document_xlsx, XlsxMode, XlsxOptions};
use serde_json::{json, Value};

use crate::cache::{resolve_output_path, ReportCache, ToolError};
use crate::tools::formulas::json_to_formula_value;
use crate::tools::{opt_bool, opt_str, opt_usize, req_str};

/// Default inline text cap (128 KiB) so large exports do not accidentally overwhelm an LLM context.
const DEFAULT_INLINE_MAX_CHARS: usize = 128 * 1024;

/// `export_report` — export a `.rpt` definition as `kdl` (compact authoring DSL) or `json`
/// (exhaustive decoded model), either inline or written to `out`.
pub fn export_report(args: &Value, cache: &mut ReportCache) -> Result<Value, ToolError> {
    let path_arg = req_str(args, "path")?;
    let format = opt_str(args, "format")?
        .unwrap_or("kdl")
        .to_ascii_lowercase();
    let out_arg = opt_str(args, "out")?;
    let max_chars = opt_usize(args, "maxChars")?.unwrap_or(DEFAULT_INLINE_MAX_CHARS);

    let cached = cache.load(path_arg)?;
    let report = cached.report();

    if let Some(out_str) = out_arg {
        let out_path = resolve_output_path(out_str, None)?;
        let mut written_assets = Vec::new();
        let text = match format.as_str() {
            "kdl" => {
                let file_name = out_path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or(out_str);
                let candidate_dir = rpt_kdl::default_assets_dir(file_name);
                let assets =
                    rpt_kdl::assets_with_dir(report, Some(&candidate_dir)).map_err(|e| {
                        ToolError::msg(format!("invalid asset directory for `{out_str}`: {e}"))
                    })?;
                let assets_dir = (!assets.is_empty()).then_some(candidate_dir);
                let kdl = rpt_kdl::to_kdl_string_with_assets_dir(report, assets_dir.as_deref())
                    .map_err(|e| ToolError::msg(format!("KDL export failed: {e}")))?;
                write_bytes(&out_path, kdl.as_bytes())?;
                let base = out_path.parent().unwrap_or_else(|| Path::new(""));
                for asset in assets {
                    let dest = base.join(&asset.path);
                    write_bytes(&dest, &asset.bytes)?;
                    written_assets.push(asset.path);
                }
                kdl
            }
            "json" => {
                let json_text = serde_json::to_string_pretty(report)
                    .map_err(|e| ToolError::msg(format!("JSON serialization failed: {e}")))?;
                write_bytes(&out_path, json_text.as_bytes())?;
                json_text
            }
            other => {
                return Err(ToolError::msg(format!(
                    "unsupported export format `{other}`; expected `kdl` or `json`"
                )));
            }
        };
        return Ok(json!({
            "path": cached.path.display().to_string(),
            "format": format,
            "out": out_path.display().to_string(),
            "bytes": text.len(),
            "assets": written_assets,
        }));
    }

    let text = match format.as_str() {
        "kdl" => rpt_kdl::to_kdl_string(report),
        "json" => serde_json::to_string_pretty(report)
            .map_err(|e| ToolError::msg(format!("JSON serialization failed: {e}")))?,
        other => {
            return Err(ToolError::msg(format!(
                "unsupported export format `{other}`; expected `kdl` or `json`"
            )));
        }
    };

    let (content, truncated) = truncate_utf8(&text, max_chars);
    Ok(json!({
        "path": cached.path.display().to_string(),
        "format": format,
        "bytes": text.len(),
        "truncated": truncated,
        "content": content,
    }))
}

/// `render_report` — render a `.rpt` using its saved data (with optional parameter overrides and
/// locale) to `pdf`, `svg`, `html`, `csv`, `tsv`, `json-rows`, or `xlsx`.
pub fn render_report(args: &Value, cache: &mut ReportCache) -> Result<Value, ToolError> {
    let path_arg = req_str(args, "path")?;
    let format = opt_str(args, "format")?
        .unwrap_or("csv")
        .to_ascii_lowercase();
    let out_arg = opt_str(args, "out")?;
    let page_one_based = opt_usize(args, "page")?;
    let locale_tag = opt_str(args, "locale")?;
    let data_only = opt_bool(args, "dataOnly")?.unwrap_or(false);
    let max_chars = opt_usize(args, "maxChars")?.unwrap_or(DEFAULT_INLINE_MAX_CHARS);

    let params = parse_render_params(args.get("params"))?;
    let locale = match locale_tag {
        Some(tag) => Locale::from_tag(tag),
        None => Locale::default(),
    };

    let font_dir_arg = opt_str(args, "fontDir")?;
    let fonts = match font_dir_arg {
        Some(dir) => {
            let dir_path = crate::cache::resolve_dir_path(dir)?;
            rpt_render::FontSource::Dir(dir_path)
        }
        None => rpt_render::FontSource::Bundled,
    };

    let image_dir_arg = opt_str(args, "imageDir")?;
    let image_resolver = match image_dir_arg {
        Some(dir) => {
            let dir_path = crate::cache::resolve_dir_path(dir)?;
            Some(DirImageResolver::new(&dir_path))
        }
        None => None,
    };

    let cached = cache.load(path_arg)?;
    let report = cached.report();
    let pages = render_with(
        report,
        RenderOptions {
            params,
            locale,
            fonts: fonts.clone(),
            image_resolver: image_resolver
                .as_ref()
                .map(|r| r as &dyn rpt_render::ImageResolver),
            ..RenderOptions::default()
        },
    );
    let page_count = pages.pages.len();
    let diagnostics: Vec<Value> = pages
        .diagnostics
        .iter()
        .map(|d| {
            json!({
                "severity": format!("{:?}", d.severity),
                "kind": format!("{:?}", d.kind),
                "message": d.message,
                "source": d.source,
            })
        })
        .collect();

    match format.as_str() {
        "pdf" => {
            let out_str = out_arg.ok_or_else(|| {
                ToolError::msg("rendering to `pdf` requires an `out` file path")
            })?;
            let out_path = resolve_output_path(out_str, Some("pdf"))?;
            let bytes = try_render_document(
                &pages,
                &PdfOptions {
                    fonts: fonts.clone(),
                    ..PdfOptions::default()
                },
            )
            .map_err(|e| ToolError::msg(format!("PDF render failed: {e}")))?;
            write_bytes(&out_path, &bytes)?;
            Ok(json!({
                "path": cached.path.display().to_string(),
                "format": "pdf",
                "out": out_path.display().to_string(),
                "bytes": bytes.len(),
                "pageCount": page_count,
                "diagnostics": diagnostics,
            }))
        }
        "xlsx" => {
            let out_str = out_arg.ok_or_else(|| {
                ToolError::msg("rendering to `xlsx` requires an `out` file path")
            })?;
            let out_path = resolve_output_path(out_str, Some("xlsx"))?;
            let opts = XlsxOptions {
                mode: if data_only {
                    XlsxMode::DataOnly
                } else {
                    XlsxMode::Formatted
                },
                ..XlsxOptions::default()
            };
            let bytes = render_document_xlsx(&pages, &opts);
            write_bytes(&out_path, &bytes)?;
            Ok(json!({
                "path": cached.path.display().to_string(),
                "format": "xlsx",
                "out": out_path.display().to_string(),
                "bytes": bytes.len(),
                "pageCount": page_count,
                "diagnostics": diagnostics,
            }))
        }
        "csv" | "tsv" => {
            let opts = if format == "tsv" {
                CsvOptions::tsv()
            } else {
                CsvOptions::default()
            };
            let text = render_document_csv(&pages, &opts);
            finish_text_render(
                &cached.path,
                &format,
                &text,
                out_arg,
                page_count,
                diagnostics,
                max_chars,
            )
        }
        "json-rows" => {
            let text = render_document_json(&pages, &JsonOptions::default());
            finish_text_render(
                &cached.path,
                "json-rows",
                &text,
                out_arg,
                page_count,
                diagnostics,
                max_chars,
            )
        }
        "html" => {
            let html = render_document_html(&pages, &HtmlOptions::default());
            finish_text_render(
                &cached.path,
                "html",
                &html,
                out_arg,
                page_count,
                diagnostics,
                max_chars,
            )
        }
        "svg" => {
            if let Some(p) = page_one_based {
                if p == 0 || p > page_count {
                    return Err(ToolError::msg(format!(
                        "page {p} out of range (report rendered {page_count} page(s))"
                    )));
                }
                let svg = render_page_svg(&pages.pages[p - 1], &pages.assets, &SvgOptions::default());
                finish_text_render(
                    &cached.path,
                    "svg",
                    &svg,
                    out_arg,
                    page_count,
                    diagnostics,
                    max_chars,
                )
            } else if let Some(out_dir_str) = out_arg {
                let svgs = render_document_svg(&pages, &SvgOptions::default());
                let out_path = Path::new(out_dir_str);
                if out_path
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("svg"))
                {
                    let first = svgs.first().map(String::as_str).unwrap_or("");
                    write_bytes(out_path, first.as_bytes())?;
                    Ok(json!({
                        "path": cached.path.display().to_string(),
                        "format": "svg",
                        "out": out_path.display().to_string(),
                        "page": 1,
                        "pageCount": page_count,
                        "bytes": first.len(),
                        "diagnostics": diagnostics,
                    }))
                } else {
                    std::fs::create_dir_all(out_path).map_err(|e| {
                        ToolError::msg(format!(
                            "cannot create directory `{}`: {e}",
                            out_path.display()
                        ))
                    })?;
                    let mut files = Vec::with_capacity(svgs.len());
                    for (idx, svg) in svgs.iter().enumerate() {
                        let file = out_path.join(format!("page-{:03}.svg", idx + 1));
                        write_bytes(&file, svg.as_bytes())?;
                        files.push(file.display().to_string());
                    }
                    Ok(json!({
                        "path": cached.path.display().to_string(),
                        "format": "svg",
                        "outDir": out_path.display().to_string(),
                        "files": files,
                        "pageCount": page_count,
                        "diagnostics": diagnostics,
                    }))
                }
            } else {
                let svg = pages
                    .pages
                    .first()
                    .map(|p| render_page_svg(p, &pages.assets, &SvgOptions::default()))
                    .unwrap_or_default();
                let (content, truncated) = truncate_utf8(&svg, max_chars);
                Ok(json!({
                    "path": cached.path.display().to_string(),
                    "format": "svg",
                    "page": if page_count > 0 { Some(1) } else { None },
                    "pageCount": page_count,
                    "bytes": svg.len(),
                    "truncated": truncated,
                    "content": content,
                    "diagnostics": diagnostics,
                }))
            }
        }
        other => Err(ToolError::msg(format!(
            "unsupported render format `{other}`; expected pdf, svg, html, csv, tsv, json-rows, or xlsx"
        ))),
    }
}

/// `anonymize_report` — strip personally identifying authoring metadata (author, last saver,
/// subreport import directory prefixes) into a new `.rpt` file, then immediately re-open the
/// written `.rpt` to verify roundtrip integrity.
pub fn anonymize_report(args: &Value, cache: &mut ReportCache) -> Result<Value, ToolError> {
    let path_arg = req_str(args, "path")?;
    let dry_run = opt_bool(args, "dryRun")?.unwrap_or(false);
    let out_arg = opt_str(args, "out")?;

    if !dry_run && out_arg.is_none() {
        return Err(ToolError::msg(
            "`out` path is required unless `dryRun` is true",
        ));
    }

    let cached = cache.load(path_arg)?;
    let source_path = cached.path.clone();
    let rpt_handle = cached.rpt().ok_or_else(|| {
        ToolError::msg("`anonymize_report` only applies to binary .rpt files, not .rpt.kdl")
    })?;
    let (bytes, report) = rpt_handle.anonymize().map_err(|e| {
        ToolError::msg(format!(
            "anonymize failed for `{}`: {}",
            source_path.display(),
            error_chain(&e)
        ))
    })?;

    let removals: Vec<Value> = report
        .removals
        .iter()
        .map(|r| {
            json!({
                "stream": r.stream,
                "field": r.field,
                "original": r.value,
                "replacement": r.replacement,
            })
        })
        .collect();

    if dry_run {
        return Ok(json!({
            "path": source_path.display().to_string(),
            "dryRun": true,
            "removalCount": removals.len(),
            "removals": removals,
        }));
    }

    let out_path = resolve_output_path(out_arg.unwrap_or_default(), Some("rpt"))?;
    write_bytes(&out_path, &bytes)?;
    cache.invalidate(&out_path);

    // Immediately re-open the written .rpt to verify structural integrity and confirm cleaned metadata.
    let reopened = Rpt::open(&out_path).map_err(|e| {
        ToolError::msg(format!(
            "wrote `{}`, but roundtrip verification failed: {}",
            out_path.display(),
            error_chain(&e)
        ))
    })?;
    let si = &reopened.report().summary_info;

    Ok(json!({
        "path": source_path.display().to_string(),
        "out": out_path.display().to_string(),
        "bytes": bytes.len(),
        "dryRun": false,
        "removalCount": removals.len(),
        "removals": removals,
        "verified": {
            "reopenedOk": true,
            "authorAfter": si.author,
            "lastSavedByAfter": si.last_saved_by,
            "objectCount": reopened.report().objects().count(),
        },
    }))
}

fn finish_text_render(
    source_path: &Path,
    format: &str,
    text: &str,
    out_arg: Option<&str>,
    page_count: usize,
    diagnostics: Vec<Value>,
    max_chars: usize,
) -> Result<Value, ToolError> {
    if let Some(out_str) = out_arg {
        let out_path = resolve_output_path(out_str, None)?;
        write_bytes(&out_path, text.as_bytes())?;
        return Ok(json!({
            "path": source_path.display().to_string(),
            "format": format,
            "out": out_path.display().to_string(),
            "bytes": text.len(),
            "pageCount": page_count,
            "diagnostics": diagnostics,
        }));
    }
    let (content, truncated) = truncate_utf8(text, max_chars);
    Ok(json!({
        "path": source_path.display().to_string(),
        "format": format,
        "bytes": text.len(),
        "pageCount": page_count,
        "truncated": truncated,
        "content": content,
        "diagnostics": diagnostics,
    }))
}

/// Sandboxed directory-backed [`rpt_render::ImageResolver`] for `render_report`'s `imageDir`.
struct DirImageResolver {
    root: std::path::PathBuf,
}

impl DirImageResolver {
    fn new(dir: &std::path::Path) -> Self {
        Self {
            root: std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf()),
        }
    }

    fn resolve_within_root(&self, rel: &std::path::Path) -> Option<std::path::PathBuf> {
        if rel.is_absolute()
            || rel
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir))
        {
            return None;
        }
        let candidate = std::fs::canonicalize(self.root.join(rel)).ok()?;
        candidate.starts_with(&self.root).then_some(candidate)
    }
}

impl rpt_render::ImageResolver for DirImageResolver {
    fn load(&self, location: &str) -> Option<Vec<u8>> {
        let normalized = location.trim().replace('\\', "/");
        if normalized.is_empty() {
            return None;
        }
        let path = self
            .resolve_within_root(std::path::Path::new(&normalized))
            .or_else(|| {
                let file_name = normalized.rsplit('/').next().filter(|s| !s.is_empty())?;
                self.resolve_within_root(std::path::Path::new(file_name))
            })?;
        std::fs::read(path).ok()
    }
}

fn parse_render_params(raw: Option<&Value>) -> Result<Parameters, ToolError> {
    let mut params = Parameters::new();
    let Some(val) = raw else {
        return Ok(params);
    };
    if val.is_null() {
        return Ok(params);
    }
    let Some(obj) = val.as_object() else {
        return Err(ToolError::msg("`params` must be a JSON object"));
    };
    for (k, v) in obj {
        params.insert(normalize_param_name(k), json_to_formula_value(v));
    }
    Ok(params)
}

fn write_bytes(path: &Path, bytes: &[u8]) -> Result<(), ToolError> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| {
                ToolError::msg(format!(
                    "cannot create directory `{}`: {e}",
                    parent.display()
                ))
            })?;
        }
    }
    std::fs::write(path, bytes)
        .map_err(|e| ToolError::msg(format!("cannot write `{}`: {e}", path.display())))
}

fn truncate_utf8(s: &str, max_chars: usize) -> (String, bool) {
    if max_chars == 0 {
        return (String::new(), !s.is_empty());
    }
    match s.char_indices().nth(max_chars) {
        Some((cut, _)) => (s[..cut].to_string(), true),
        None => (s.to_string(), false),
    }
}
