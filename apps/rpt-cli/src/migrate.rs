//! `migrate` — convert a binary `.rpt` file to open `.rpt.kdl` + extracted sidecar assets and
//! verify round-trip fidelity from disk.
//!
//! Built for migrating legacy Crystal Reports portfolios off proprietary `.rpt` binaries: exports
//! the full render-fidelity KDL representation, writes embedded pictures into a collision-safe
//! `<stem>.assets/` sidecar directory next to the `.rpt.kdl`, and (unless `--no-verify` is passed)
//! immediately re-reads the written files from disk to prove byte-identical KDL idempotency and
//! asset preservation.

use std::path::Path;

use rpt_reader::model::FieldKindData;
use rpt_reader::Rpt;
use serde::Serialize;

use crate::util::{print_json, CliError};

pub(crate) const HELP: &str = "\
rpt migrate — convert a Crystal Reports (.rpt) file to verified open .rpt.kdl + assets

Decodes <file.rpt>, writes its full render-fidelity KDL representation to <out.rpt.kdl> alongside
any extracted sidecar picture assets (scoped under <stem>.assets/ so multiple reports can share an
output directory without overwriting each other), and immediately re-reads the written output from
disk to verify byte-identical KDL idempotency and asset preservation.

The resulting .rpt.kdl can be inspected/diffed in Git, loaded directly by `rpt-render` and
`rpt-mcp`, or fed to AI tooling to migrate into modern target stacks while verifying parity
against the original .rpt.

USAGE:
    rpt migrate <file.rpt> -o <out.rpt.kdl> [OPTIONS]
    rpt migrate <file.rpt> <out.rpt.kdl> [OPTIONS]

ARGS:
    <file.rpt>             the binary Crystal Reports file to convert
    -o, --output <path>    destination .rpt.kdl path (or pass as second positional argument)

OPTIONS:
    --no-verify            skip the post-write disk round-trip verification check
    --strict               fail instead of warning when the .rpt did not decode completely
    --json                 emit a machine-readable JSON summary to stdout
    -h, --help             show this help

ABOUT:
    Part of the rpt-forge project — a pure-Rust engine for the Crystal Reports (.rpt) format.
    Homepage:     https://github.com/BlueBlock/rpt-forge
    Report bugs:  https://github.com/BlueBlock/rpt-forge/issues
";

#[derive(Serialize)]
struct MigrateSummary<'a> {
    input: &'a str,
    output: &'a str,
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

/// Convert `input` (`.rpt`) to `output` (`.rpt.kdl` + sidecar assets) and optionally verify
/// round-trip fidelity directly from the written files on disk.
pub(crate) fn run(
    input: &str,
    output: &str,
    verify: bool,
    strict: bool,
    json: bool,
) -> Result<(), CliError> {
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

    if json {
        let summary = MigrateSummary {
            input,
            output,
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
        print_json(&summary);
    } else {
        let status = if verify { "verified" } else { "unverified" };
        eprintln!(
            "migrate: {input} -> {output} ({} bytes, {} asset{}, {} subreport{}, {status})",
            kdl.len(),
            assets.len(),
            if assets.len() == 1 { "" } else { "s" },
            report.subreports.len(),
            if report.subreports.len() == 1 {
                ""
            } else {
                "s"
            }
        );
    }

    crate::util::report_coverage(&coverage, input, strict)?;
    Ok(())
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
}
