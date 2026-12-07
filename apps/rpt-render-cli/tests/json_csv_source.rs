//! `rpt-render --json`, `--json-table`, `--csv`, and `--csv-delimiter`, driven through the real
//! binary.
//!
//! Fixture-gated like the rest of the suite: tests that need a committed `.rpt` skip when absent.
#![allow(missing_docs)]

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const RPT_RENDER: &str = env!("CARGO_BIN_EXE_rpt-render");

fn report() -> Option<PathBuf> {
    let path = rpt_test_support::fixture("tests/fixtures/reports/worrall/AlphaISOsByCountry.rpt");
    path.is_file().then_some(path)
}

fn scratch(name: &str, ext: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "rpt-render-json-csv-{name}-{}.{ext}",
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
fn json_array_and_multitable_object_feed_report_and_compose_with_selection() {
    let Some(report) = report() else {
        eprintln!("skipping: fixture not present");
        return;
    };

    // 1. Top-level JSON array binds automatically to the report's primary table alias.
    let arr_path = scratch("countries-array", "json");
    let arr_json = r#"[
        {"id": 1, "name": "Arboria", "alpha_2_code": "AR", "alpha_3_code": "ARB", "numeric_code": 101, "internet_cctld": ".ar"},
        {"id": 2, "name": "Azuria",  "alpha_2_code": "AZ", "alpha_3_code": "AZU", "numeric_code": 102, "internet_cctld": ".az"},
        {"id": 3, "name": "Banovia", "alpha_2_code": "BA", "alpha_3_code": "BAN", "numeric_code": 111, "internet_cctld": ".ba"}
    ]"#;
    std::fs::write(&arr_path, arr_json).expect("write json array fixture");

    let out_arr = scratch("out-arr", "pdf");
    let res_arr = run(
        &report,
        &["--json", arr_path.to_str().expect("utf8 path")],
        &out_arr,
    );
    assert!(
        res_arr.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&res_arr.stderr)
    );
    assert_eq!(rows(&res_arr), 3);
    assert!(std::fs::read(&out_arr).expect("pdf").starts_with(b"%PDF-"));

    // 2. Multi-table JSON object + --selection filters rows cleanly.
    let obj_path = scratch("countries-object", "json");
    let obj_json = format!(
        r#"{{"countries_all_iso": {arr_json}, "other": [{{"id": 99, "name": "Ignored"}}]}}"#
    );
    std::fs::write(&obj_path, obj_json).expect("write json object fixture");

    let out_sel = scratch("out-sel", "pdf");
    let res_sel = run(
        &report,
        &[
            "--json",
            obj_path.to_str().expect("utf8 path"),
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
    assert!(std::fs::read(&out_sel).expect("pdf").starts_with(b"%PDF-"));

    // 3. Explicit --json-table selection works on a multi-table JSON payload.
    let out_tbl = scratch("out-tbl", "pdf");
    let res_tbl = run(
        &report,
        &[
            "--json",
            obj_path.to_str().expect("utf8 path"),
            "--json-table",
            "countries_all_iso",
        ],
        &out_tbl,
    );
    assert!(
        res_tbl.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&res_tbl.stderr)
    );
    assert_eq!(rows(&res_tbl), 3);

    // 4. Stdin piping (`--json -`) works for host-app data push without temp files.
    let out_stdin = scratch("out-stdin", "pdf");
    let mut child = Command::new(RPT_RENDER)
        .arg(&report)
        .args(["--json", "-", "-o"])
        .arg(&out_stdin)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn rpt-render");
    child
        .stdin
        .take()
        .expect("stdin pipe")
        .write_all(arr_json.as_bytes())
        .expect("write stdin");
    let res_stdin = child.wait_with_output().expect("wait rpt-render");
    assert!(
        res_stdin.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&res_stdin.stderr)
    );
    assert_eq!(rows(&res_stdin), 3);
    assert!(std::fs::read(&out_stdin)
        .expect("pdf")
        .starts_with(b"%PDF-"));

    for p in [arr_path, obj_path, out_arr, out_sel, out_tbl, out_stdin] {
        let _ = std::fs::remove_file(p);
    }
}

#[test]
fn csv_and_tsv_datasources_feed_report() {
    let Some(report) = report() else {
        eprintln!("skipping: fixture not present");
        return;
    };

    let csv_path = scratch("countries", "csv");
    let csv = "\
id,name,alpha_2_code,alpha_3_code,numeric_code,internet_cctld
1,Arboria,AR,ARB,101,.ar
2,\"Azuria, North\",AZ,AZU,102,.az
";
    std::fs::write(&csv_path, csv).expect("write csv");

    let out_csv = scratch("out-csv", "pdf");
    let res_csv = run(
        &report,
        &["--csv", csv_path.to_str().expect("utf8 path")],
        &out_csv,
    );
    assert!(
        res_csv.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&res_csv.stderr)
    );
    assert_eq!(rows(&res_csv), 2);
    assert!(std::fs::read(&out_csv).expect("pdf").starts_with(b"%PDF-"));

    let tsv_path = scratch("countries", "tsv");
    let tsv = "\
id\tname\talpha_2_code\talpha_3_code\tnumeric_code\tinternet_cctld
10\tSolaria\tSO\tSOL\t201\t.so
";
    std::fs::write(&tsv_path, tsv).expect("write tsv");

    let out_tsv = scratch("out-tsv", "pdf");
    let res_tsv = run(
        &report,
        &[
            "--csv",
            tsv_path.to_str().expect("utf8 path"),
            "--csv-delimiter",
            "tab",
        ],
        &out_tsv,
    );
    assert!(
        res_tsv.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&res_tsv.stderr)
    );
    assert_eq!(rows(&res_tsv), 1);
    assert!(std::fs::read(&out_tsv).expect("pdf").starts_with(b"%PDF-"));

    for p in [csv_path, tsv_path, out_csv, out_tsv] {
        let _ = std::fs::remove_file(p);
    }
}

#[test]
fn json_and_csv_flag_conflicts_and_missing_parent_are_refused() {
    let Some(report) = report() else {
        eprintln!("skipping: fixture not present");
        return;
    };
    let out = scratch("refused", "pdf");

    for pair in [
        &["--json", "a.json", "--saved"][..],
        &["--json", "a.json", "--db"][..],
        &["--json", "a.json", "--xml", "a.xml"][..],
        &["--json", "a.json", "--csv", "a.csv"][..],
        &["--csv", "a.csv", "--saved"][..],
    ] {
        let res = run(&report, pair, &out);
        assert!(!res.status.success());
        let stderr = String::from_utf8_lossy(&res.stderr);
        assert!(stderr.contains("mutually exclusive"), "stderr: {stderr}");
        assert!(!out.exists());
    }

    let res = run(&report, &["--json-table", "Orders"], &out);
    assert!(!res.status.success());
    let stderr = String::from_utf8_lossy(&res.stderr);
    assert!(
        stderr.contains("--json-table requires --json"),
        "stderr: {stderr}"
    );
    assert!(!out.exists());

    let res = run(&report, &["--csv-delimiter", "tab"], &out);
    assert!(!res.status.success());
    let stderr = String::from_utf8_lossy(&res.stderr);
    assert!(
        stderr.contains("--csv-delimiter requires --csv"),
        "stderr: {stderr}"
    );
    assert!(!out.exists());
}
