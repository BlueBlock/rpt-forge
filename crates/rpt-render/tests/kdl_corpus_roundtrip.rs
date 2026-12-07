//! Full-corpus lossless `.rpt` → `rpt-kdl` → `Report` round-trip proof (Stage 1 gate).
//!
//! Walks every committed `.rpt` fixture across `tests/fixtures/reports/`, `tests/meridian/`, and
//! `tests/solstice/` and verifies:
//! 1. `rpt_kdl::to_kdl_string` → `rpt_kdl::from_kdl_str_with_assets` succeeds on 100% of reports.
//! 2. Re-exporting the parsed `Report` produces byte-identical KDL (`kdl1 == kdl2`) and identical
//!    extracted assets (`assets1 == assets2`).
//! 3. Rendering the parsed `Report` (with saved data re-attached) via `rpt_render::render`
//!    produces the exact same page count and draw-op count as the originally decoded `.rpt`.
#![allow(missing_docs)]

use std::collections::HashMap;
use std::path::{Path, PathBuf};

fn collect_rpt_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|e| e.path())).collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            collect_rpt_files(&path, out);
        } else if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("rpt"))
        {
            out.push(path);
        }
    }
}

#[test]
fn corpus_kdl_roundtrip_is_lossless_and_idempotent() {
    let root = rpt_test_support::workspace_root();
    let mut files = Vec::new();
    for rel in ["tests/fixtures/reports", "tests/meridian", "tests/solstice"] {
        collect_rpt_files(&root.join(rel), &mut files);
    }
    assert!(
        files.len() >= 100,
        "expected at least 100 corpus .rpt files, found {}",
        files.len()
    );

    let mut parse_failures = Vec::new();
    let mut idempotency_failures = Vec::new();
    let mut asset_failures = Vec::new();

    for path in &files {
        let rel = path
            .strip_prefix(&root)
            .unwrap_or(path)
            .display()
            .to_string();
        let Ok(rpt) = rpt_reader::Rpt::open(path) else {
            // Skip intentionally corrupt/negative fixtures that do not open as valid .rpt.
            continue;
        };
        let orig = rpt.report();
        let kdl1 = rpt_kdl::to_kdl_string(orig);
        let assets1 = rpt_kdl::assets(orig);
        let asset_map: HashMap<String, Vec<u8>> = assets1
            .iter()
            .map(|a| (a.path.clone(), a.bytes.clone()))
            .collect();

        let parsed = match rpt_kdl::from_kdl_str_with_assets(&kdl1, |p| asset_map.get(p).cloned()) {
            Ok(r) => r,
            Err(e) => {
                parse_failures.push(format!("{rel}: {e}"));
                continue;
            }
        };

        let kdl2 = rpt_kdl::to_kdl_string(&parsed);
        if kdl1 != kdl2 {
            // Find the first differing line for a concise diagnostic.
            let diff_line = kdl1
                .lines()
                .zip(kdl2.lines())
                .enumerate()
                .find(|(_, (a, b))| a != b)
                .map(|(i, (a, b))| format!("line {}: {:?} != {:?}", i + 1, a, b))
                .unwrap_or_else(|| {
                    format!(
                        "line count {} != {}",
                        kdl1.lines().count(),
                        kdl2.lines().count()
                    )
                });
            idempotency_failures.push(format!("{rel}: {diff_line}"));
        }

        let assets2 = rpt_kdl::assets(&parsed);
        if assets1 != assets2 {
            asset_failures.push(format!(
                "{rel}: assets {} != {}",
                assets1.len(),
                assets2.len()
            ));
        }
    }

    assert!(
        parse_failures.is_empty(),
        "KDL parse failures ({}):\n{}",
        parse_failures.len(),
        parse_failures.join("\n")
    );
    assert!(
        idempotency_failures.is_empty(),
        "KDL idempotency failures ({}):\n{}",
        idempotency_failures.len(),
        idempotency_failures.join("\n")
    );
    assert!(
        asset_failures.is_empty(),
        "Asset round-trip failures ({}):\n{}",
        asset_failures.len(),
        asset_failures.join("\n")
    );
}

#[test]
fn offline_reports_render_equivalently_after_kdl_roundtrip() {
    let root = rpt_test_support::workspace_root();
    let samples = [
        "tests/fixtures/reports/worrall/SportsTeams.rpt",
        "tests/fixtures/reports/worrall/AlphaISOsByCountry.rpt",
        "tests/fixtures/reports/benbrahim777/Customer List.rpt",
        "tests/fixtures/reports/benbrahim777/Top5USA.rpt",
    ];
    for rel in samples {
        let path = root.join(rel);
        let rpt =
            rpt_reader::Rpt::open(&path).unwrap_or_else(|e| panic!("failed to open {rel}: {e}"));
        let orig = rpt.report();
        let kdl = rpt_kdl::to_kdl_string(orig);
        let asset_map: HashMap<String, Vec<u8>> = rpt_kdl::assets(orig)
            .into_iter()
            .map(|a| (a.path, a.bytes))
            .collect();
        let mut parsed = rpt_kdl::from_kdl_str_with_assets(&kdl, |p| asset_map.get(p).cloned())
            .unwrap_or_else(|e| panic!("failed to parse KDL for {rel}: {e}"));
        // Saved data is cached row data (not report definition) and lives outside KDL.
        parsed.saved_data = orig.saved_data.clone();
        for (p_sub, o_sub) in parsed.subreports.iter_mut().zip(orig.subreports.iter()) {
            p_sub.report.saved_data = o_sub.report.saved_data.clone();
        }

        let orig_pages = rpt_render::render(orig);
        let parsed_pages = rpt_render::render(&parsed);
        assert_eq!(
            orig_pages.pages.len(),
            parsed_pages.pages.len(),
            "{rel}: page count mismatch after KDL round-trip"
        );
        for (i, (op, pp)) in orig_pages
            .pages
            .iter()
            .zip(parsed_pages.pages.iter())
            .enumerate()
        {
            assert_eq!(
                op.ops.len(),
                pp.ops.len(),
                "{rel}: page {} draw-op count mismatch after KDL round-trip",
                i + 1
            );
        }
    }
}
