//! Path validation and mtime-keyed in-memory cache of decoded `.rpt` reports.
//!
//! MCP clients frequently make several faceted calls against the same report in sequence
//! (`get_report_summary` → `get_data_sources` → `list_formulas` → `check_formulas`) or run
//! repeated `search_reports` queries over a directory. Caching the decoded [`Rpt`] keyed by
//! canonical path, file length, and modification time keeps follow-up calls instantaneous while
//! automatically invalidating whenever the file changes on disk.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use rpt_reader::model::Report;
use rpt_reader::{error_chain, Rpt};

/// A user-facing failure returned from a tool call (surfaced as an MCP `isError: true` result).
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct ToolError(pub String);

impl ToolError {
    /// Construct a [`ToolError`] from any displayable message.
    pub fn msg(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

/// Decoded backing handle for a [`CachedReport`] (either binary `.rpt` or open `.rpt.kdl`).
#[derive(Debug)]
pub enum LoadedReport {
    /// Decoded binary `.rpt` handle (report model, coverage, streams, saved data).
    Rpt(Box<Rpt>),
    /// Parsed `.rpt.kdl` / `.kdl` report model with sibling sidecar assets hydrated.
    Kdl(Box<Report>),
}

/// One decoded report held in [`ReportCache`].
#[derive(Debug)]
pub struct CachedReport {
    /// Canonical path of the `.rpt` or `.rpt.kdl` file on disk.
    pub path: PathBuf,
    /// File length in bytes at load time.
    pub size_bytes: u64,
    /// Last modification timestamp at load time, when reported by the OS.
    pub modified: Option<SystemTime>,
    /// The decoded report handle (`.rpt` or `.rpt.kdl`).
    pub source: LoadedReport,
}

impl CachedReport {
    /// Return the semantic [`Report`] model regardless of whether the file was `.rpt` or `.rpt.kdl`.
    pub fn report(&self) -> &Report {
        match &self.source {
            LoadedReport::Rpt(rpt) => rpt.report(),
            LoadedReport::Kdl(report) => report,
        }
    }

    /// Return the underlying binary [`Rpt`] handle, or `None` when loaded from `.rpt.kdl`.
    pub fn rpt(&self) -> Option<&Rpt> {
        match &self.source {
            LoadedReport::Rpt(rpt) => Some(rpt),
            LoadedReport::Kdl(_) => None,
        }
    }

    /// Returns `true` when this entry was loaded from a `.kdl` / `.rpt.kdl` document.
    pub fn is_kdl(&self) -> bool {
        matches!(self.source, LoadedReport::Kdl(_))
    }
}

/// In-memory cache of opened `.rpt` files, invalidated by `(size_bytes, modified)`.
#[derive(Debug, Default)]
pub struct ReportCache {
    entries: HashMap<PathBuf, CachedReport>,
}

impl ReportCache {
    /// Create an empty cache.
    pub fn new() -> Self {
        Self::default()
    }

    /// Resolve and load a `.rpt` file, reusing a cached decode when the file's size and
    /// modification time match.
    ///
    /// # Errors
    ///
    /// Returns [`ToolError`] if `input` is not an existing `.rpt` file or fails to decode.
    pub fn load(&mut self, input: &str) -> Result<&CachedReport, ToolError> {
        let canonical = resolve_rpt_path(input)?;
        let meta = std::fs::metadata(&canonical)
            .map_err(|e| ToolError::msg(format!("cannot stat `{}`: {e}", canonical.display())))?;
        let size_bytes = meta.len();
        let modified = meta.modified().ok();

        let is_fresh = self.entries.get(&canonical).is_some_and(|entry| {
            entry.size_bytes == size_bytes && modified.is_some() && entry.modified == modified
        });

        if !is_fresh {
            let is_kdl = canonical
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("kdl"));
            let source = if is_kdl {
                let text = std::fs::read_to_string(&canonical).map_err(|e| {
                    ToolError::msg(format!("cannot read `{}`: {e}", canonical.display()))
                })?;
                let base = canonical.parent().unwrap_or_else(|| Path::new(""));
                let report = rpt_kdl::from_kdl_str_with_assets(&text, |rel| {
                    std::fs::read(base.join(rel)).ok()
                })
                .map_err(|e| {
                    ToolError::msg(format!(
                        "failed to parse KDL `{}`: {e}",
                        canonical.display()
                    ))
                })?;
                LoadedReport::Kdl(Box::new(report))
            } else {
                let rpt = Rpt::open(&canonical).map_err(|e| {
                    ToolError::msg(format!(
                        "failed to decode `{}`: {}",
                        canonical.display(),
                        error_chain(&e)
                    ))
                })?;
                LoadedReport::Rpt(Box::new(rpt))
            };
            self.entries.insert(
                canonical.clone(),
                CachedReport {
                    path: canonical.clone(),
                    size_bytes,
                    modified,
                    source,
                },
            );
        }

        // The entry was either already present and fresh or just inserted above.
        Ok(&self.entries[&canonical])
    }

    /// Remove a cached entry (for example after overwriting a `.rpt` on disk).
    pub fn invalidate(&mut self, path: &Path) {
        self.entries.remove(path);
        if let Ok(canonical) = std::fs::canonicalize(path) {
            self.entries.remove(&canonical);
        }
    }

    /// Number of reports currently cached.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` when no reports are cached.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// Validate that `input` points to an existing `.rpt` or `.kdl` (`.rpt.kdl`) file and return its
/// canonical path.
///
/// # Errors
///
/// Returns [`ToolError`] if `input` is empty, does not have a `.rpt` or `.kdl` extension, does not
/// exist, or is not a regular file.
pub fn resolve_rpt_path(input: &str) -> Result<PathBuf, ToolError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(ToolError::msg("report path must not be empty"));
    }
    let raw = Path::new(trimmed);
    let supported = raw
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("rpt") || e.eq_ignore_ascii_case("kdl"));
    if !supported {
        return Err(ToolError::msg(format!(
            "only .rpt and .kdl (.rpt.kdl) files are supported: `{trimmed}`"
        )));
    }
    let canonical = std::fs::canonicalize(raw)
        .map_err(|e| ToolError::msg(format!("report not found `{trimmed}`: {e}")))?;
    let meta = std::fs::metadata(&canonical)
        .map_err(|e| ToolError::msg(format!("cannot read metadata for `{trimmed}`: {e}")))?;
    if !meta.is_file() {
        return Err(ToolError::msg(format!("path is not a file: `{trimmed}`")));
    }
    Ok(canonical)
}

/// Validate that `input` points to an existing regular file and return its canonical path.
///
/// # Errors
///
/// Returns [`ToolError`] if `input` is empty, does not exist, or is not a regular file.
pub fn resolve_file_path(input: &str) -> Result<PathBuf, ToolError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(ToolError::msg("file path must not be empty"));
    }
    let canonical = std::fs::canonicalize(Path::new(trimmed))
        .map_err(|e| ToolError::msg(format!("file not found `{trimmed}`: {e}")))?;
    let meta = std::fs::metadata(&canonical)
        .map_err(|e| ToolError::msg(format!("cannot read metadata for `{trimmed}`: {e}")))?;
    if !meta.is_file() {
        return Err(ToolError::msg(format!("path is not a file: `{trimmed}`")));
    }
    Ok(canonical)
}

/// Validate that `input` points to an existing directory and return its canonical path.
///
/// # Errors
///
/// Returns [`ToolError`] if `input` is empty, does not exist, or is not a directory.
pub fn resolve_dir_path(input: &str) -> Result<PathBuf, ToolError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(ToolError::msg("directory path must not be empty"));
    }
    let canonical = std::fs::canonicalize(Path::new(trimmed))
        .map_err(|e| ToolError::msg(format!("directory not found `{trimmed}`: {e}")))?;
    let meta = std::fs::metadata(&canonical)
        .map_err(|e| ToolError::msg(format!("cannot read metadata for `{trimmed}`: {e}")))?;
    if !meta.is_dir() {
        return Err(ToolError::msg(format!(
            "path is not a directory: `{trimmed}`"
        )));
    }
    Ok(canonical)
}

/// Validate an output file path, optionally requiring a specific file extension (without leading dot).
///
/// # Errors
///
/// Returns [`ToolError`] if `input` is empty or does not match `required_ext`.
pub fn resolve_output_path(input: &str, required_ext: Option<&str>) -> Result<PathBuf, ToolError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(ToolError::msg("output path must not be empty"));
    }
    let path = PathBuf::from(trimmed);
    if let Some(ext) = required_ext {
        let ok = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case(ext));
        if !ok {
            return Err(ToolError::msg(format!(
                "output path `{trimmed}` must have a `.{ext}` extension"
            )));
        }
    }
    Ok(path)
}

/// Recursively collect every `.rpt` file under `dir`, skipping hidden entries (leading `.`),
/// sorted lexicographically for deterministic ordering.
pub fn collect_rpt_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    walk_dir(dir, &mut out);
    out.sort();
    out
}

fn walk_dir(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        if name.to_string_lossy().starts_with('.') {
            continue;
        }
        let path = entry.path();
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_dir() {
            walk_dir(&path, out);
        } else if ft.is_file()
            && path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("rpt") || e.eq_ignore_ascii_case("kdl"))
        {
            out.push(path);
        }
    }
}
