//! Multi-format output tests for `rpt-render --format` (`pdf`, `svg`, `html`, `csv`, `tsv`,
//! `json-rows`, `xlsx`, `--data-only`, `--page`, and extension inference) driven through the real
//! compiled binary.
#![allow(missing_docs)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const RPT_RENDER: &str = env!("CARGO_BIN_EXE_rpt-render");

fn sports_report() -> Option<PathBuf> {
    let path = rpt_test_support::fixture("tests/fixtures/reports/worrall/SportsTeams.rpt");
    path.is_file().then_some(path)
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "rpt-render-multiformat-{name}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn run(report: &Path, args: &[&str]) -> Output {
    Command::new(RPT_RENDER)
        .arg(report)
        .args(args)
        .output()
        .expect("rpt-render runs")
}

#[test]
fn multi_format_outputs_and_extension_inference_work_end_to_end() {
    let Some(report) = sports_report() else {
        eprintln!("skipping: fixture not present");
        return;
    };
    let dir = temp_dir("all");

    // 1. CSV to stdout (no -o needed for text formats).
    let csv_stdout = run(&report, &["--format", "csv"]);
    assert!(
        csv_stdout.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&csv_stdout.stderr)
    );
    let csv_text = String::from_utf8(csv_stdout.stdout).expect("utf8 csv");
    assert!(!csv_text.trim().is_empty(), "CSV output must be non-empty");

    // 2. TSV inferred from .tsv extension.
    let tsv_path = dir.join("out.tsv");
    let tsv_res = run(&report, &["-o", tsv_path.to_str().unwrap()]);
    assert!(
        tsv_res.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&tsv_res.stderr)
    );
    let tsv_text = std::fs::read_to_string(&tsv_path).expect("read tsv");
    assert!(!tsv_text.trim().is_empty());

    // 3. JSON rows inferred from .json extension AND explicit --format json-rows to stdout.
    let json_path = dir.join("out.json");
    let json_res = run(&report, &["-o", json_path.to_str().unwrap()]);
    assert!(
        json_res.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&json_res.stderr)
    );
    let json_text = std::fs::read_to_string(&json_path).expect("read json");
    let trimmed_json = json_text.trim();
    assert!(
        trimmed_json.starts_with('[') || trimmed_json.starts_with('{'),
        "expected JSON rows, got: {}",
        &trimmed_json[..trimmed_json.len().min(80)]
    );

    let json_stdout = run(&report, &["--format", "json-rows"]);
    assert!(json_stdout.status.success());
    assert_eq!(String::from_utf8(json_stdout.stdout).unwrap(), json_text);

    // 4. HTML inferred from .html extension.
    let html_path = dir.join("out.html");
    let html_res = run(&report, &["-o", html_path.to_str().unwrap()]);
    assert!(
        html_res.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&html_res.stderr)
    );
    let html_text = std::fs::read_to_string(&html_path).expect("read html");
    assert!(html_text.contains("<html") && html_text.contains("<svg"));

    // 5. SVG single page via --page 1 and multi-page directory via -f svg -o <dir>.
    let svg_p1 = dir.join("page1.svg");
    let svg_p1_res = run(
        &report,
        &[
            "--format",
            "svg",
            "--page",
            "1",
            "-o",
            svg_p1.to_str().unwrap(),
        ],
    );
    assert!(
        svg_p1_res.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&svg_p1_res.stderr)
    );
    assert!(std::fs::read_to_string(&svg_p1).unwrap().contains("<svg"));

    let svg_dir = dir.join("svgs");
    let svg_dir_res = run(&report, &["-f", "svg", "-o", svg_dir.to_str().unwrap()]);
    assert!(
        svg_dir_res.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&svg_dir_res.stderr)
    );
    let page_001 = svg_dir.join("page-001.svg");
    assert!(page_001.is_file(), "expected {}", page_001.display());
    assert!(std::fs::read_to_string(&page_001).unwrap().contains("<svg"));

    // Out-of-range --page fails cleanly.
    let bad_page = run(&report, &["-f", "svg", "--page", "9999"]);
    assert!(!bad_page.status.success());
    assert!(String::from_utf8_lossy(&bad_page.stderr).contains("out of range"));

    // 6. XLSX (formatted + --data-only) inferred from .xlsx extension.
    let xlsx_path = dir.join("formatted.xlsx");
    let xlsx_res = run(&report, &["-o", xlsx_path.to_str().unwrap()]);
    assert!(
        xlsx_res.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&xlsx_res.stderr)
    );
    assert!(std::fs::read(&xlsx_path)
        .unwrap()
        .starts_with(b"PK\x03\x04"));

    let xlsx_raw = dir.join("raw.xlsx");
    let xlsx_raw_res = run(&report, &["--data-only", "-o", xlsx_raw.to_str().unwrap()]);
    assert!(
        xlsx_raw_res.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&xlsx_raw_res.stderr)
    );
    assert!(std::fs::read(&xlsx_raw).unwrap().starts_with(b"PK\x03\x04"));

    // 7. PNG extension is explicitly refused.
    let png_path = dir.join("nope.png");
    let png_res = run(&report, &["-o", png_path.to_str().unwrap()]);
    assert!(!png_res.status.success());
    assert!(!png_path.exists());

    let _ = std::fs::remove_dir_all(&dir);
}
