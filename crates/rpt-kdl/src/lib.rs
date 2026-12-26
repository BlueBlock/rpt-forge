//! Export and parse the rpt-forge semantic report model ([`rpt_model::Report`]) as a
//! [KDL](https://kdl.dev) document — a human-readable, sparsely-defaulted open-source
//! representation (`.rpt.kdl`) for inspecting, diffing, lightly adjusting during transition, and
//! migrating away from proprietary binary `.rpt` files.
//!
//! This is a hand-written bidirectional node mapping (not a generic serde derive) whose readability
//! *is* the format — construct kinds as node names, the
//! identifying name as the first argument, scalars as `key=value` properties, nested structs and
//! `Vec`s as child nodes in model order, and only non-default values emitted. Geometry stays in raw
//! twips, colors render as `#rrggbb`, enums as kebab-case tokens (an unmapped engine code falls
//! back to its raw integer), and formula bodies render as KDL multi-line strings.
//!
//! Binary payloads never enter the KDL: an embedded picture emits a `source="…"` reference to a
//! sidecar file, [`assets`] returns the matching bytes in memory for a caller to write out, and
//! [`from_kdl_str_with_assets`] / [`from_document_with_assets`] re-hydrate those bytes via a
//! caller-supplied resolver (the crate itself performs no I/O). OLE embeds, which the model keeps
//! only as a digest, are listed under an `embeds` node by reference.
//!
//! The crate depends only on [`rpt_model`], [`kdl`], and `thiserror`: no decoder, no I/O,
//! WASM-safe. A lossless carrier for undecoded residue/raw/stream nodes is out of scope here.
//!
//! ```no_run
//! # fn demo(report: &rpt_model::Report) -> Result<(), rpt_kdl::Error> {
//! let kdl = rpt_kdl::to_kdl_string(report);
//! let parsed = rpt_kdl::from_kdl_str(&kdl)?;
//! # let _ = parsed;
//! # Ok(())
//! # }
//! ```

#![forbid(unsafe_code)]

mod assets;
mod build;
mod document;
mod enums;
mod error;
mod format;
mod objects;
mod parse_document;
mod parse_enums;
mod parse_format;
mod parse_objects;
mod parse_util;

pub use assets::{assets, assets_with_dir, default_assets_dir, Asset};
pub use error::Error;

use kdl::{KdlDocument, KdlEntryFormat, KdlValue};
use rpt_model::Report;

/// Build a [`KdlDocument`] for `report`: a single top-level `report` node with its full child tree.
///
/// The document is autoformatted (indented, one node per line) and its multi-line string values —
/// formula bodies, text content — are rendered as KDL triple-quoted blocks. [`to_kdl_string`] is
/// this document's textual form.
pub fn to_document(report: &Report) -> KdlDocument {
    build_document(report, None)
}

/// Build a [`KdlDocument`] for `report` carrying an optional report-scoped `assets-dir="…"`
/// property on the root `report` node.
///
/// Pair this with [`assets_with_dir`] using the same `assets_dir` (for example from
/// [`default_assets_dir`]) so multiple `.rpt.kdl` files exported into the same directory store
/// their sidecar pictures in isolated subdirectories without colliding. Passing `None` or
/// `Some("")` omits `assets-dir` and matches [`to_document`].
///
/// # Errors
///
/// Returns [`Error::InvalidValue`] if `assets_dir` is an absolute path, contains backslashes,
/// NUL bytes, Windows drive prefixes, `.` / `..` traversal segments, or empty interior segments.
pub fn to_document_with_assets_dir(
    report: &Report,
    assets_dir: Option<&str>,
) -> Result<KdlDocument, Error> {
    let normalized = match assets_dir {
        Some(raw) => assets::normalize_assets_dir(raw, "report", "assets-dir")?,
        None => None,
    };
    Ok(build_document(report, normalized.as_deref()))
}

/// Export `report` to formatted KDL document text.
pub fn to_kdl_string(report: &Report) -> String {
    to_document(report).to_string()
}

/// Export `report` to formatted KDL document text carrying an optional report-scoped
/// `assets-dir="…"` property on the root `report` node.
///
/// # Errors
///
/// Returns [`Error::InvalidValue`] if `assets_dir` fails relative-path validation (see
/// [`to_document_with_assets_dir`]).
pub fn to_kdl_string_with_assets_dir(
    report: &Report,
    assets_dir: Option<&str>,
) -> Result<String, Error> {
    Ok(to_document_with_assets_dir(report, assets_dir)?.to_string())
}

fn build_document(report: &Report, assets_dir: Option<&str>) -> KdlDocument {
    let mut doc = KdlDocument::new();
    doc.nodes_mut()
        .push(document::report_node_with_assets_dir(report, assets_dir).build());
    doc.autoformat();
    patch_multiline(&mut doc, 0);
    doc
}

/// Parse a [`KdlDocument`] back into a [`Report`].
///
/// Picture nodes carrying a `source="…"` reference leave [`rpt_model::PictureObject::data`] empty;
/// use [`from_document_with_assets`] to hydrate embedded picture bytes from sidecar files or an
/// in-memory asset map.
///
/// # Errors
///
/// Returns [`Error`] if the document is missing its root `report` node, contains an unrecognized
/// node or enum token, or has a property/argument with an invalid type or out-of-range integer.
pub fn from_document(doc: &KdlDocument) -> Result<Report, Error> {
    from_document_with_assets(doc, |_| None)
}

/// Parse a [`KdlDocument`] back into a [`Report`], resolving embedded picture `source="…"` paths
/// through `resolver`.
///
/// Each path passed to `resolver` is scope-qualified in the exact form emitted by [`assets`] (e.g.
/// `embed-1.bmp`, `sub-1/embed-2.png`). Returning `None` leaves that picture's `data` empty.
///
/// # Errors
///
/// Returns [`Error`] on structural, type, enum, color, or integer-range validation failures.
pub fn from_document_with_assets<F>(doc: &KdlDocument, mut resolver: F) -> Result<Report, Error>
where
    F: FnMut(&str) -> Option<Vec<u8>>,
{
    parse_document::parse_document(doc, &mut resolver)
}

/// Parse KDL document text back into a [`Report`].
///
/// Picture nodes carrying a `source="…"` reference leave [`rpt_model::PictureObject::data`] empty;
/// use [`from_kdl_str_with_assets`] to hydrate embedded picture bytes.
///
/// # Errors
///
/// Returns [`Error::Syntax`] if `input` is not valid KDL, or another [`Error`] variant if the
/// document does not conform to the `rpt-kdl` schema.
pub fn from_kdl_str(input: &str) -> Result<Report, Error> {
    from_kdl_str_with_assets(input, |_| None)
}

/// Parse KDL document text back into a [`Report`], resolving embedded picture `source="…"` paths
/// through `resolver`.
///
/// Each path passed to `resolver` matches the scope-qualified [`Asset::path`] produced by
/// [`assets`].
///
/// # Errors
///
/// Returns [`Error::Syntax`] if `input` is not valid KDL, or another [`Error`] variant if the
/// document does not conform to the `rpt-kdl` schema.
pub fn from_kdl_str_with_assets<F>(input: &str, resolver: F) -> Result<Report, Error>
where
    F: FnMut(&str) -> Option<Vec<u8>>,
{
    let doc = KdlDocument::parse(input)?;
    from_document_with_assets(&doc, resolver)
}

/// Rewrite every multi-line string value in the (already autoformatted) document as a KDL
/// triple-quoted block indented one level below its owning node, so formula bodies and text content
/// read as literal blocks rather than `\n`-escaped one-liners.
///
/// `depth` is the nesting depth of `doc`'s nodes (0 for the top level); content is indented at
/// `depth + 1` levels of four spaces, matching the autoformatter. Values containing a backslash or an
/// existing `"""` are left in the escaped one-line form the autoformatter produced, so the output is
/// always valid KDL that round-trips to the same string.
fn patch_multiline(doc: &mut KdlDocument, depth: usize) {
    for node in doc.nodes_mut() {
        for entry in node.entries_mut() {
            let value = match entry.value() {
                KdlValue::String(s) => s.clone(),
                _ => continue,
            };
            if value.contains('\n')
                && !value.contains('\r')
                && !value.contains('\\')
                && !value.contains("\"\"\"")
            {
                // The autoformatter cleared each entry's format, so the node stringifier now inserts
                // the inter-entry space itself. Setting a format opts this entry out of that, so the
                // leading space must be restored here alongside the multi-line value representation.
                entry.set_format(KdlEntryFormat {
                    value_repr: multiline_repr(&value, (depth + 1) * 4),
                    leading: " ".into(),
                    ..Default::default()
                });
            }
        }
        if let Some(children) = node.children_mut() {
            patch_multiline(children, depth + 1);
        }
    }
}

/// The KDL triple-quoted representation of `content`, with each line (and the closing `"""`) indented
/// by `indent` spaces — the whitespace prefix KDL strips back off on parse, so the round-tripped value
/// equals `content`.
fn multiline_repr(content: &str, indent: usize) -> String {
    let pad = " ".repeat(indent);
    let mut out = String::from("\"\"\"\n");
    for line in content.split('\n') {
        out.push_str(&pad);
        out.push_str(line);
        out.push('\n');
    }
    out.push_str(&pad);
    out.push_str("\"\"\"");
    out
}
