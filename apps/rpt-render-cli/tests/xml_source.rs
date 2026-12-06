//! `rpt-render --xml` and `--xml-table`, driven through the real binary.
//!
//! Fixture-gated like the rest of the suite: tests that need a committed `.rpt` skip when absent.
#![allow(missing_docs)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const RPT_RENDER: &str = env!("CARGO_BIN_EXE_rpt-render");

fn report() -> Option<PathBuf> {
    let path = rpt_test_support::fixture("tests/fixtures/reports/worrall/AlphaISOsByCountry.rpt");
    path.is_file().then_some(path)
}

fn scratch(name: &str, ext: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "rpt-render-xml-{name}-{}.{ext}",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&path);
    path
}

fn run(report: &Path, args: &[&str], out: &Path) -> Output {
    Command::new(RPT_RENDER)
        .arg(report)
        .args(args)
        .arg("-o")
        .arg(out)
        .output()
        .expect("rpt-render runs")
}

fn rows(output: &Output) -> usize {
    let log = String::from_utf8_lossy(&output.stderr);
    let line = log
        .lines()
        .find(|l| l.contains("row(s)") && l.contains("done"))
        .unwrap_or_else(|| panic!("no `done: N row(s)` line in the log:\n{log}"));
    let tail = line.split("done:").nth(1).expect("done: ").trim();
    tail.split_whitespace()
        .next()
        .and_then(|n| n.parse().ok())
        .unwrap_or_else(|| panic!("no row count in {line:?}"))
}

#[test]
fn xml_datasource_feeds_report_and_composes_with_selection() {
    let Some(report) = report() else {
        eprintln!("skipping: fixture not present");
        return;
    };
    let xml_path = scratch("countries", "xml");
    let xml = r#"<?xml version="1.0" encoding="utf-8"?>
<NewDataSet>
  <countries_all_iso>
    <id>1</id>
    <name>Arboria</name>
    <alpha_2_code>AR</alpha_2_code>
    <alpha_3_code>ARB</alpha_3_code>
    <numeric_code>101</numeric_code>
    <internet_cctld>.ar</internet_cctld>
  </countries_all_iso>
  <countries_all_iso>
    <id>2</id>
    <name>Azuria</name>
    <alpha_2_code>AZ</alpha_2_code>
    <alpha_3_code>AZU</alpha_3_code>
    <numeric_code>102</numeric_code>
    <internet_cctld>.az</internet_cctld>
  </countries_all_iso>
  <countries_all_iso>
    <id>3</id>
    <name>Banovia</name>
    <alpha_2_code>BA</alpha_2_code>
    <alpha_3_code>BAN</alpha_3_code>
    <numeric_code>111</numeric_code>
    <internet_cctld>.ba</internet_cctld>
  </countries_all_iso>
</NewDataSet>"#;
    std::fs::write(&xml_path, xml).expect("write xml fixture");

    let out_all = scratch("out-all", "pdf");
    let res_all = run(
        &report,
        &["--xml", xml_path.to_str().expect("utf8 path")],
        &out_all,
    );
    assert!(
        res_all.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&res_all.stderr)
    );
    assert_eq!(rows(&res_all), 3);
    let pdf_bytes = std::fs::read(&out_all).expect("read pdf");
    assert!(pdf_bytes.starts_with(b"%PDF-"));

    let out_sel = scratch("out-sel", "pdf");
    let res_sel = run(
        &report,
        &[
            "--xml",
            xml_path.to_str().expect("utf8 path"),
            "--selection",
            "{countries_all_iso.id} >= 2",
        ],
        &out_sel,
    );
    assert!(
        res_sel.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&res_sel.stderr)
    );
    assert_eq!(rows(&res_sel), 2);

    let _ = std::fs::remove_file(&xml_path);
    let _ = std::fs::remove_file(&out_all);
    let _ = std::fs::remove_file(&out_sel);
}

#[test]
fn xml_flag_mutual_exclusion_and_missing_parent_flag_are_refused() {
    let Some(report) = report() else {
        eprintln!("skipping: fixture not present");
        return;
    };
    let out = scratch("refused", "pdf");

    for pair in [
        &["--xml", "x.xml", "--saved"][..],
        &["--xml", "x.xml", "--db"][..],
    ] {
        let res = run(&report, pair, &out);
        assert!(!res.status.success());
        let stderr = String::from_utf8_lossy(&res.stderr);
        assert!(stderr.contains("mutually exclusive"), "stderr: {stderr}");
        assert!(!out.exists());
    }

    let res = run(&report, &["--xml-table", "Orders"], &out);
    assert!(!res.status.success());
    let stderr = String::from_utf8_lossy(&res.stderr);
    assert!(
        stderr.contains("--xml-table requires --xml"),
        "stderr: {stderr}"
    );
    assert!(!out.exists());
}
