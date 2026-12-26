//! `migrate` — convert a binary `.rpt` file (or an entire directory of `.rpt` files) to open
//! `.rpt.kdl` + extracted sidecar assets and verify round-trip fidelity from disk.
//!
//! Built for migrating legacy Crystal Reports portfolios off proprietary `.rpt` binaries: exports
//! the full render-fidelity KDL representation, writes embedded pictures into a collision-safe
//! `<stem>.assets/` sidecar directory next to the `.rpt.kdl`, and (unless `--no-verify` is passed)
//! immediately re-reads the written files from disk to prove byte-identical KDL idempotency and
//! asset preservation.

use std::path::{Path, PathBuf};

use rpt_reader::model::FieldKindData;
use rpt_reader::Rpt;
use serde::Serialize;

use crate::audit::collect_report_files;
use crate::util::{print_json, CliError};

pub(crate) const HELP: &str = "\
rpt migrate — convert Crystal Reports (.rpt) file(s) to verified open .rpt.kdl + assets

Decodes <file.rpt> (or recursively scans <dir> in batch mode), writes each report's full
render-fidelity KDL representation to <out.rpt.kdl> (or mirrored under <out-dir>) alongside any
extracted sidecar picture assets (scoped under <stem>.assets/ so multiple reports can share an
output directory without overwriting each other), and immediately re-reads the written output from
disk to verify byte-identical KDL idempotency and asset preservation.

The resulting .rpt.kdl can be inspected/diffed in Git, loaded directly by `rpt-render` and
`rpt-mcp`, or fed to AI tooling to migrate into modern target stacks while verifying parity
against the original .rpt.

USAGE:
    rpt migrate <file.rpt> -o <out.rpt.kdl | out-dir> [OPTIONS]
    rpt migrate <dir>      -o <out-dir>               [OPTIONS]
    rpt migrate <in> <out>                            [OPTIONS]

ARGS:
    <file.rpt | dir>       a single binary .rpt file or a directory to migrate recursively
    -o, --output <path>    destination .rpt.kdl path or output directory (or second positional arg)

OPTIONS:
    --no-verify            skip the post-write disk round-trip verification check
    --strict               fail instead of warning when a .rpt did not decode completely
    --json                 emit a machine-readable JSON summary to stdout
    -h, --help             show this help

ABOUT:
    Part of the rpt-forge project — a pure-Rust engine for the Crystal Reports (.rpt) format.
    Homepage:     https://github.com/BlueBlock/rpt-forge
    Report bugs:  https://github.com/BlueBlock/rpt-forge/issues
";

#[derive(Serialize)]
struct MigrateSummary {
    input: String,
    output: String,
    kdl_bytes: usize,
    assets: Vec<String>,
    subreports: usize,
    tables: usize,
    parameters: usize,
    formulas: usize,
    verified: bool,
    coverage_complete: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    warning: Option<String>,
}

#[derive(Serialize)]
struct BatchReportEntry {
    input: String,
    output: String,
    status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    summary: Option<MigrateSummary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

#[derive(Serialize)]
struct BatchMigrateSummary {
    mode: &'static str,
    input_dir: String,
    output_dir: String,
    total: usize,
    migrated: usize,
    failed: usize,
    total_kdl_bytes: usize,
    total_assets: usize,
    verified: bool,
    reports: Vec<BatchReportEntry>,
}

/// Convert `input` (a single `.rpt` file or a directory of `.rpt` files) to `.rpt.kdl` +
/// `<stem>.assets/` sidecar assets and optionally verify round-trip fidelity directly from disk.
pub(crate) fn run(
    input: &str,
    output: &str,
    verify: bool,
    strict: bool,
    json: bool,
) -> Result<(), CliError> {
    let in_path = Path::new(input);
    if in_path.is_dir() {
        return run_batch(in_path, Path::new(output), verify, strict, json);
    }

    let out_path = Path::new(output);
    let resolved_out: PathBuf = if out_path.is_dir() {
        let stem = in_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("report");
        out_path.join(format!("{stem}.rpt.kdl"))
    } else {
        out_path.to_path_buf()
    };
    let resolved_out_str = resolved_out.to_string_lossy().into_owned();
    let (summary, coverage) = migrate_single(input, &resolved_out_str, verify)?;

    if json {
        print_json(&summary);
    } else {
        let status = if verify { "verified" } else { "unverified" };
        eprintln!(
            "migrate: {} -> {} ({} bytes, {} asset{}, {} subreport{}, {status})",
            summary.input,
            summary.output,
            summary.kdl_bytes,
            summary.assets.len(),
            if summary.assets.len() == 1 { "" } else { "s" },
            summary.subreports,
            if summary.subreports == 1 { "" } else { "s" }
        );
    }

    crate::util::report_coverage(&coverage, input, strict)?;
    Ok(())
}

fn run_batch(
    in_dir: &Path,
    out_dir: &Path,
    verify: bool,
    strict: bool,
    json: bool,
) -> Result<(), CliError> {
    let files = collect_report_files(in_dir, true)?;
    if files.is_empty() {
        return Err(CliError::Migrate(format!(
            "no .rpt files found under `{}`",
            in_dir.display()
        )));
    }
    std::fs::create_dir_all(out_dir)
        .map_err(|e| CliError::io(format!("cannot create `{}`", out_dir.display()), e))?;

    let mut entries = Vec::with_capacity(files.len());
    let mut migrated = 0usize;
    let mut failed = 0usize;
    let mut total_kdl_bytes = 0usize;
    let mut total_assets = 0usize;

    for file in &files {
        let rel = file.strip_prefix(in_dir).unwrap_or(file);
        let stem = rel.file_stem().and_then(|s| s.to_str()).unwrap_or("report");
        let dest_rel = match rel.parent() {
            Some(p) if !p.as_os_str().is_empty() => p.join(format!("{stem}.rpt.kdl")),
            _ => PathBuf::from(format!("{stem}.rpt.kdl")),
        };
        let dest_path = out_dir.join(&dest_rel);
        let in_str = file.to_string_lossy().into_owned();
        let out_str = dest_path.to_string_lossy().into_owned();

        match migrate_single(&in_str, &out_str, verify) {
            Ok((summary, coverage)) => {
                if let Err(strict_err) = crate::util::report_coverage(&coverage, &in_str, strict) {
                    failed += 1;
                    entries.push(BatchReportEntry {
                        input: in_str,
                        output: out_str,
                        status: "error",
                        summary: Some(summary),
                        error: Some(strict_err.to_string()),
                    });
                } else {
                    migrated += 1;
                    total_kdl_bytes += summary.kdl_bytes;
                    total_assets += summary.assets.len();
                    if !json {
                        let status = if verify { "verified" } else { "unverified" };
                        eprintln!(
                            "migrate: {} -> {} ({} bytes, {} asset{}, {status})",
                            rel.display(),
                            dest_rel.display(),
                            summary.kdl_bytes,
                            summary.assets.len(),
                            if summary.assets.len() == 1 { "" } else { "s" },
                        );
                    }
                    entries.push(BatchReportEntry {
                        input: in_str,
                        output: out_str,
                        status: "ok",
                        summary: Some(summary),
                        error: None,
                    });
                }
            }
            Err(err) => {
                failed += 1;
                if !json {
                    eprintln!("migrate: {} -> ERROR: {err}", rel.display());
                }
                entries.push(BatchReportEntry {
                    input: in_str,
                    output: out_str,
                    status: "error",
                    summary: None,
                    error: Some(err.to_string()),
                });
            }
        }
    }

    let summary = BatchMigrateSummary {
        mode: "batch",
        input_dir: in_dir.to_string_lossy().into_owned(),
        output_dir: out_dir.to_string_lossy().into_owned(),
        total: files.len(),
        migrated,
        failed,
        total_kdl_bytes,
        total_assets,
        verified: verify,
        reports: entries,
    };

    if json {
        print_json(&summary);
    } else {
        let status = if verify { "verified" } else { "unverified" };
        eprintln!(
            "migrate: {migrated}/{} reports migrated into {} ({total_kdl_bytes} bytes, \
             {total_assets} assets, {status})",
            files.len(),
            out_dir.display()
        );
    }

    if failed > 0 {
        return Err(CliError::Migrate(format!(
            "batch migration completed with {failed} failure(s) out of {} report(s)",
            files.len()
        )));
    }
    Ok(())
}

fn migrate_single(
    input: &str,
    output: &str,
    verify: bool,
) -> Result<(MigrateSummary, rpt_reader::DecodeCoverage), CliError> {
    let rpt = Rpt::open(input)?;
    let coverage = rpt.decode_coverage();
    let report = rpt.report();
    let out_path = Path::new(output);
    let file_name = out_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(output);
    let candidate_dir = rpt_kdl::default_assets_dir(file_name);
    let assets = rpt_kdl::assets_with_dir(report, Some(&candidate_dir))
        .map_err(|e| CliError::Migrate(format!("invalid asset directory for `{output}`: {e}")))?;
    let assets_dir = (!assets.is_empty()).then_some(candidate_dir);
    let kdl = rpt_kdl::to_kdl_string_with_assets_dir(report, assets_dir.as_deref())
        .map_err(|e| CliError::Migrate(format!("KDL export failed for `{output}`: {e}")))?;

    if let Some(parent) = out_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|e| CliError::io(format!("cannot create `{}`", parent.display()), e))?;
        }
    }
    std::fs::write(out_path, &kdl)
        .map_err(|e| CliError::io(format!("cannot write `{output}`"), e))?;

    let base = out_path.parent().unwrap_or_else(|| Path::new(""));
    for asset in &assets {
        let dest = base.join(&asset.path);
        if let Some(dir) = dest.parent() {
            std::fs::create_dir_all(dir)
                .map_err(|e| CliError::io(format!("cannot create `{}`", dir.display()), e))?;
        }
        std::fs::write(&dest, &asset.bytes)
            .map_err(|e| CliError::io(format!("cannot write `{}`", dest.display()), e))?;
    }

    if verify {
        let disk_kdl = std::fs::read_to_string(out_path)
            .map_err(|e| CliError::io(format!("cannot re-read `{output}` for verification"), e))?;
        let parsed =
            rpt_kdl::from_kdl_str_with_assets(&disk_kdl, |rel| std::fs::read(base.join(rel)).ok())
                .map_err(|e| {
                    CliError::Migrate(format!("verification parse failed for `{output}`: {e}"))
                })?;

        let kdl2 = rpt_kdl::to_kdl_string_with_assets_dir(&parsed, assets_dir.as_deref()).map_err(
            |e| CliError::Migrate(format!("verification export failed for `{output}`: {e}")),
        )?;
        if kdl2 != kdl {
            return Err(CliError::Migrate(format!(
                "verification failed for `{output}`: re-exported KDL differed from written KDL"
            )));
        }
        let assets2 = rpt_kdl::assets_with_dir(&parsed, assets_dir.as_deref()).map_err(|e| {
            CliError::Migrate(format!("verification assets failed for `{output}`: {e}"))
        })?;
        if assets2 != assets {
            return Err(CliError::Migrate(format!(
                "verification failed for `{output}`: hydrated assets ({}) differed from extracted assets ({})",
                assets2.len(),
                assets.len()
            )));
        }
    }

    let parameters = report
        .data_definition
        .field_definitions
        .iter()
        .filter(|f| matches!(f.kind, FieldKindData::Parameter(_)))
        .count();
    let formulas = report
        .data_definition
        .field_definitions
        .iter()
        .filter(|f| matches!(f.kind, FieldKindData::Formula(_)))
        .count();
    let warning = coverage.warning();

    let summary = MigrateSummary {
        input: input.to_string(),
        output: output.to_string(),
        kdl_bytes: kdl.len(),
        assets: assets.iter().map(|a| a.path.clone()).collect(),
        subreports: report.subreports.len(),
        tables: report.database.tables.len(),
        parameters,
        formulas,
        verified: verify,
        coverage_complete: warning.is_none(),
        warning,
    };
    Ok((summary, coverage))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrate_writes_verified_kdl_and_sidecar_assets() {
        let fixture =
            rpt_test_support::fixture("tests/solstice/reports/hardware/02_equipment_catalog.rpt");
        let tmp = std::env::temp_dir().join(format!("rpt-cli-migrate-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let out = tmp.join("02_equipment_catalog.rpt.kdl");

        run(
            fixture.to_str().expect("utf8 path"),
            out.to_str().expect("utf8 out"),
            true,
            false,
            false,
        )
        .expect("migrate must succeed and verify");

        assert!(out.is_file(), "output .rpt.kdl must exist");
        let kdl = std::fs::read_to_string(&out).expect("read kdl");
        assert!(
            kdl.contains("assets-dir=") && kdl.contains("02_equipment_catalog.assets"),
            "migrated KDL must scope sidecar assets to <stem>.assets"
        );
        assert!(
            tmp.join("02_equipment_catalog.assets").is_dir(),
            "sidecar assets directory must exist"
        );
        let parsed =
            rpt_kdl::from_kdl_str_with_assets(&kdl, |rel| std::fs::read(tmp.join(rel)).ok())
                .expect("written KDL + assets must parse");
        assert!(
            !rpt_kdl::assets(&parsed).is_empty(),
            "sidecar assets must be written and re-hydrated"
        );

        // Migrating a second report with embedded pictures into the same output directory must not
        // collide with or overwrite the first report's sidecar assets.
        let fixture_b =
            rpt_test_support::fixture("tests/solstice/reports/hardware/01_customer_statement.rpt");
        let out_b = tmp.join("01_customer_statement.rpt.kdl");
        run(
            fixture_b.to_str().expect("utf8 path"),
            out_b.to_str().expect("utf8 out"),
            true,
            false,
            false,
        )
        .expect("second migrate in same dir must succeed");

        assert!(tmp.join("01_customer_statement.assets").is_dir());
        let expected_a = rpt_kdl::assets(Rpt::open(&fixture).unwrap().report());
        let expected_b = rpt_kdl::assets(Rpt::open(&fixture_b).unwrap().report());
        let reloaded_a =
            rpt_kdl::from_kdl_str_with_assets(&std::fs::read_to_string(&out).unwrap(), |rel| {
                std::fs::read(tmp.join(rel)).ok()
            })
            .unwrap();
        let reloaded_b =
            rpt_kdl::from_kdl_str_with_assets(&std::fs::read_to_string(&out_b).unwrap(), |rel| {
                std::fs::read(tmp.join(rel)).ok()
            })
            .unwrap();
        assert_eq!(rpt_kdl::assets(&reloaded_a), expected_a);
        assert_eq!(rpt_kdl::assets(&reloaded_b), expected_b);

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn migrate_batch_directory_preserves_structure_and_isolates_assets() {
        let src_dir = rpt_test_support::fixture("tests/solstice/reports/hardware");
        let tmp =
            std::env::temp_dir().join(format!("rpt-cli-migrate-batch-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);

        run(
            src_dir.to_str().expect("utf8 src"),
            tmp.to_str().expect("utf8 out"),
            true,
            true,
            false,
        )
        .expect("batch directory migrate must succeed with --strict and verification");

        assert!(tmp.join("01_customer_statement.rpt.kdl").is_file());
        assert!(tmp.join("01_customer_statement.assets").is_dir());
        assert!(tmp.join("02_equipment_catalog.rpt.kdl").is_file());
        assert!(tmp.join("02_equipment_catalog.assets").is_dir());
        assert!(tmp.join("05_invoice_aging_crosstab.rpt.kdl").is_file());

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
