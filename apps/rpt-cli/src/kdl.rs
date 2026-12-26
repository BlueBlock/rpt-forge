//! `kdl` — export the report as a KDL document (the human-readable authoring surface).
//!
//! Decodes the `.rpt` directly (no runtime, no database) and serialises its semantic model to KDL
//! via `rpt-kdl`. Embedded picture bytes are never written into the KDL: each references a sidecar
//! file, which this command writes next to the output document when an output path is given.

use std::path::Path;

use rpt_reader::Rpt;

use crate::util::CliError;

pub(crate) const HELP: &str = "\
rpt kdl — export a Crystal Reports (.rpt) file to KDL

Decodes the .rpt binary directly and serialises its semantic model to a KDL document: construct
kinds as nodes, names as arguments, scalars as key=value properties, nested structs and lists as
child nodes, and only non-default values emitted. Geometry stays in raw twips, colors render as
#rrggbb, enums as kebab-case tokens, and formula bodies as multi-line strings.

Embedded picture bytes never enter the KDL: each picture references a sidecar file (embed-N.<ext>,
namespaced per subreport). When an output path is given, those sidecar files are written under a
collision-safe <stem>.assets/ directory alongside the .kdl document (recorded via assets-dir on
the root report node).

USAGE:
    rpt kdl <file.rpt> [out.kdl] [--strict]

ARGS:
    <file.rpt>    the report to read
    [out.kdl]     output path; if omitted, KDL is written to stdout (sidecar assets are not written)

OPTIONS:
    --strict      fail instead of warning when the report did not decode completely
    -h, --help    show this help

ABOUT:
    Part of the rpt-forge project — a pure-Rust engine for the Crystal Reports (.rpt) format.
    Homepage:     https://github.com/BlueBlock/rpt-forge
    Report bugs:  https://github.com/BlueBlock/rpt-forge/issues
";

/// Export `input` to KDL. With `output`, writes the document there plus any embedded picture assets
/// as sidecar files; without it, prints the KDL to stdout (assets are not written).
///
/// Warns when `input` did not decode completely, so a partial export is not mistaken for a faithful
/// one; `strict` makes that an error instead.
pub(crate) fn run(input: &str, output: Option<&str>, strict: bool) -> Result<(), CliError> {
    let rpt = Rpt::open(input)?;
    let coverage = rpt.decode_coverage();
    let report = rpt.report();
    match output {
        None => {
            let kdl = rpt_kdl::to_kdl_string(report);
            print!("{kdl}");
        }
        Some(path) => {
            let out_path = Path::new(path);
            let file_name = out_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(path);
            let candidate_dir = rpt_kdl::default_assets_dir(file_name);
            let assets = rpt_kdl::assets_with_dir(report, Some(&candidate_dir)).map_err(|e| {
                CliError::Migrate(format!("invalid asset directory for `{path}`: {e}"))
            })?;
            let assets_dir = (!assets.is_empty()).then_some(candidate_dir);
            let kdl = rpt_kdl::to_kdl_string_with_assets_dir(report, assets_dir.as_deref())
                .map_err(|e| CliError::Migrate(format!("KDL export failed for `{path}`: {e}")))?;

            if let Some(parent) = out_path.parent() {
                if !parent.as_os_str().is_empty() {
                    std::fs::create_dir_all(parent).map_err(|e| {
                        CliError::io(format!("cannot create `{}`", parent.display()), e)
                    })?;
                }
            }
            std::fs::write(out_path, &kdl)
                .map_err(|e| CliError::io(format!("cannot write `{path}`"), e))?;
            let base = out_path.parent().unwrap_or_else(|| Path::new(""));
            for asset in &assets {
                let dest = base.join(&asset.path);
                if let Some(dir) = dest.parent() {
                    std::fs::create_dir_all(dir).map_err(|e| {
                        CliError::io(format!("cannot create `{}`", dir.display()), e)
                    })?;
                }
                std::fs::write(&dest, &asset.bytes)
                    .map_err(|e| CliError::io(format!("cannot write `{}`", dest.display()), e))?;
            }
            eprintln!(
                "kdl: {input} -> {path} ({} bytes, {} asset{})",
                kdl.len(),
                assets.len(),
                if assets.len() == 1 { "" } else { "s" }
            );
        }
    }
    // Reported after the write, as `json-dump` does: the document is still produced and useful
    // for diagnosis, and `--strict` changes only the exit status.
    crate::util::report_coverage(&coverage, input, strict)?;
    Ok(())
}
