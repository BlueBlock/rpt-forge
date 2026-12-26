//! Binary asset extraction — the picture bytes a report embeds, kept *out* of the KDL.
//!
//! The KDL never carries raw binary: a picture node instead emits a scope-relative `source="…"`
//! reference (see [`picture_reference`]), and this module returns the matching bytes in memory so a
//! caller can write them as sidecar files. The crate performs no I/O itself, so it stays WASM-safe;
//! the reference in the KDL and the [`Asset::path`] here are produced from the same key, so they line
//! up file-for-file.

use rpt_model::{ImageFormat, PictureObject, Report, ReportObjectKind};

use crate::error::Error;

/// One extracted binary payload: the sidecar file path a caller should write it to, plus its bytes.
///
/// [`path`](Self::path) is scope-qualified (prefixed by an optional report-level `assets-dir` and
/// a per-subreport `sub-N/` segment) so it is unique across the whole report tree and across
/// sibling reports exported into the same directory; the KDL reference on the picture node is the
/// same path relative to that picture's report scope.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asset {
    /// The suggested sidecar file path, relative to the KDL document (e.g. `embed-1.bmp`,
    /// `invoice.assets/embed-1.bmp`, `invoice.assets/sub-1/embed-2.png`).
    pub path: String,
    /// The renderable image file bytes (a bare DIB is wrapped into a valid `.bmp`).
    pub bytes: Vec<u8>,
}

/// Every embedded picture payload in `report` and its subreports, in document order.
///
/// Pair this with [`to_kdl_string`](crate::to_kdl_string): write the KDL to `report.kdl`, then write
/// each asset's [`bytes`](Asset::bytes) to its [`path`](Asset::path) alongside it. Reports with no
/// embedded picture bytes yield an empty vector.
///
/// When exporting multiple reports into the same directory, prefer [`assets_with_dir`] paired with
/// [`to_kdl_string_with_assets_dir`](crate::to_kdl_string_with_assets_dir) and
/// [`default_assets_dir`] so sibling reports do not overwrite each other's sidecar files.
pub fn assets(report: &Report) -> Vec<Asset> {
    let mut out = Vec::new();
    collect(report, "", &mut out);
    out
}

/// Every embedded picture payload in `report` and its subreports, prefixed with an optional
/// relative `assets_dir` (e.g. `"invoice.assets"`).
///
/// Pair this with [`to_kdl_string_with_assets_dir`](crate::to_kdl_string_with_assets_dir) using the
/// same `assets_dir` so the root `report` node's `assets-dir="..."` property matches the written
/// sidecar paths. Passing `None` or `Some("")` matches [`assets`].
///
/// # Errors
///
/// Returns [`Error::InvalidValue`] if `assets_dir` is an absolute path, contains backslashes,
/// NUL bytes, Windows drive prefixes, `.` / `..` traversal segments, or empty interior segments.
pub fn assets_with_dir(report: &Report, assets_dir: Option<&str>) -> Result<Vec<Asset>, Error> {
    let prefix = match assets_dir {
        Some(raw) => match normalize_assets_dir(raw, "report", "assets-dir")? {
            Some(dir) => format!("{dir}/"),
            None => String::new(),
        },
        None => String::new(),
    };
    let mut out = Vec::new();
    collect(report, &prefix, &mut out);
    Ok(out)
}

/// Derive a collision-safe, relative sidecar directory name from a `.rpt.kdl` / `.kdl` file path
/// or file name (e.g. `"out/02_equipment_catalog.rpt.kdl"` → `"02_equipment_catalog.assets"`).
///
/// Strips any leading directory segments (both `/` and `\`), removes a trailing `.rpt.kdl` or
/// `.kdl` suffix (ASCII case-insensitively), sanitizes the stem to filesystem-safe ASCII
/// characters, and appends `".assets"`.
pub fn default_assets_dir(kdl_file_name: &str) -> String {
    let base = kdl_file_name
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(kdl_file_name);
    let lower = base.to_ascii_lowercase();
    let stem = if lower.ends_with(".rpt.kdl") {
        &base[..base.len() - ".rpt.kdl".len()]
    } else if lower.ends_with(".kdl") {
        &base[..base.len() - ".kdl".len()]
    } else {
        base
    };
    let sanitized: String = stem
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.') {
                c
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = sanitized.trim_matches(['-', '.']);
    let clean = if trimmed.is_empty() || trimmed.contains("..") {
        let collapsed = trimmed.replace("..", "-");
        let collapsed = collapsed.trim_matches(['-', '.']);
        if collapsed.is_empty() {
            "report".to_string()
        } else {
            collapsed.to_string()
        }
    } else {
        trimmed.to_string()
    };
    format!("{clean}.assets")
}

/// Validate and normalize a relative `assets-dir` string (trimming trailing `/` while rejecting
/// absolute paths, backslashes, drive prefixes, `.` / `..` segments, and empty interior segments).
pub(crate) fn normalize_assets_dir(
    raw: &str,
    node: &str,
    key: &str,
) -> Result<Option<String>, Error> {
    if raw.is_empty() {
        return Ok(None);
    }
    if raw.starts_with('/') || raw.contains('\\') || raw.contains('\0') {
        return Err(invalid_asset_path(node, key, raw));
    }
    let trimmed = raw.trim_end_matches('/');
    if trimmed.is_empty() {
        return Err(invalid_asset_path(node, key, raw));
    }
    validate_segments(trimmed, node, key, raw)?;
    Ok(Some(trimmed.to_string()))
}

/// Validate a relative picture `source` path against path-traversal and absolute-path patterns.
pub(crate) fn validate_asset_source(raw: &str, node: &str, key: &str) -> Result<(), Error> {
    if raw.is_empty()
        || raw.starts_with('/')
        || raw.ends_with('/')
        || raw.contains('\\')
        || raw.contains('\0')
    {
        return Err(invalid_asset_path(node, key, raw));
    }
    validate_segments(raw, node, key, raw)
}

fn validate_segments(path: &str, node: &str, key: &str, raw: &str) -> Result<(), Error> {
    for seg in path.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." || seg.contains(':') {
            return Err(invalid_asset_path(node, key, raw));
        }
    }
    Ok(())
}

fn invalid_asset_path(node: &str, key: &str, raw: &str) -> Error {
    Error::InvalidValue {
        node: node.to_string(),
        key: key.to_string(),
        expected: "relative asset path without `..`, backslashes, or drive prefix",
        found: raw.to_string(),
    }
}

fn collect(report: &Report, prefix: &str, out: &mut Vec<Asset>) {
    for obj in report.objects() {
        if let ReportObjectKind::Picture(p) = &obj.kind {
            if let (Some(reference), Some(bytes)) = (picture_reference(p, &obj.name), p.to_bmp()) {
                out.push(Asset {
                    path: format!("{prefix}{reference}"),
                    bytes: bytes.into_owned(),
                });
            }
        }
    }
    for (i, sub) in report.subreports.iter().enumerate() {
        collect(&sub.report, &format!("{prefix}sub-{}/", i + 1), out);
    }
}

/// The scope-relative reference (and sidecar file name) for a picture's bytes, or `None` when the
/// picture carries no embedded payload. Keyed by the OLE embedding ordinal when present (unique within
/// a report scope), else by the object name.
pub(crate) fn picture_reference(p: &PictureObject, name: &str) -> Option<String> {
    if p.data.is_empty() {
        return None;
    }
    let ext = extension(p.image_format());
    let base = match p.ole_ordinal {
        Some(n) => format!("embed-{n}"),
        None => sanitize(name),
    };
    Some(format!("{base}.{ext}"))
}

/// A filesystem-safe stem from an object name (non-alphanumerics collapse to `-`).
fn sanitize(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let trimmed = s.trim_matches('-');
    if trimmed.is_empty() {
        "picture".to_string()
    } else {
        trimmed.to_string()
    }
}

/// The file extension for an [`ImageFormat`] (a bare DIB is written as `.bmp`).
fn extension(fmt: ImageFormat) -> &'static str {
    match fmt {
        ImageFormat::Bmp | ImageFormat::Dib => "bmp",
        ImageFormat::Png => "png",
        ImageFormat::Jpeg => "jpg",
        ImageFormat::Gif => "gif",
        ImageFormat::Tiff => "tif",
        ImageFormat::Tga => "tga",
        ImageFormat::Pcx => "pcx",
        ImageFormat::Pict => "pct",
        ImageFormat::Wmf => "wmf",
        ImageFormat::Emf => "emf",
        _ => "bin",
    }
}
