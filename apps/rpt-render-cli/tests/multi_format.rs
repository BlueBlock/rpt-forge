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

fn subreport_saved_report() -> Option<PathBuf> {
    let path =
        rpt_test_support::fixture("tests/fixtures/reports/benbrahim777/Top5USAsubCanada.rpt");
    path.is_file().then_some(path)
}

#[test]
fn font_map_pages_burst_group1_and_subreport_saved_data_work_end_to_end() {
    let Some(report) = subreport_saved_report() else {
        eprintln!("skipping: Top5USAsubCanada fixture not present");
        return;
    };
    let dir = temp_dir("ergonomics");

    // 1. Subreport saved data renders end-to-end under `--saved` (Canadian Orders subreport rows).
    let full_csv = run(&report, &["--saved", "-f", "csv"]);
    assert!(
        full_csv.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&full_csv.stderr)
    );
    let full_text = String::from_utf8(full_csv.stdout).expect("utf8");
    assert!(
        full_text.contains("Canadian Orders") && full_text.contains("Halifax Cycle Centre"),
        "expected subreport saved data rows in CSV: {full_text}"
    );

    // 2. `--pages 2` slices to only page 2 (containing Canadian Orders, excluding page 1 chart/USA list).
    let p2_csv = run(&report, &["--saved", "--pages", "2", "-f", "csv"]);
    assert!(
        p2_csv.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&p2_csv.stderr)
    );
    let p2_text = String::from_utf8(p2_csv.stdout).expect("utf8");
    assert!(p2_text.contains("Canadian Orders"));
    assert!(!p2_text.contains("Psycho-Cycle"));

    // `--pages 2` also works for PDF and rejects out-of-range ranges cleanly.
    let p2_pdf = dir.join("page2.pdf");
    let p2_pdf_res = run(
        &report,
        &["--saved", "--pages", "2", "-o", p2_pdf.to_str().unwrap()],
    );
    assert!(
        p2_pdf_res.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&p2_pdf_res.stderr)
    );
    assert!(std::fs::read(&p2_pdf).unwrap().starts_with(b"%PDF-"));

    let bad_pages = run(&report, &["--saved", "--pages", "99", "-f", "csv"]);
    assert!(!bad_pages.status.success());
    assert!(String::from_utf8_lossy(&bad_pages.stderr).contains("out of range"));

    // 3. `--font-map` remaps font families consistently across SVG and PDF.
    let mapped_svg = dir.join("mapped.svg");
    let mapped_res = run(
        &report,
        &[
            "--saved",
            "--font-map",
            "Arial=Liberation Mono",
            "--pages",
            "2",
            "-f",
            "svg",
            "-o",
            mapped_svg.to_str().unwrap(),
        ],
    );
    assert!(
        mapped_res.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&mapped_res.stderr)
    );
    let svg_text = std::fs::read_to_string(&mapped_svg).expect("read svg");
    assert!(
        svg_text.contains("Liberation Mono"),
        "expected mapped font family in SVG output"
    );

    // 4. `--burst-group1` splits the grouped report into one PDF per Group-1 instance.
    let burst_dir = dir.join("burst");
    let burst_res = run(
        &report,
        &[
            "--saved",
            "--burst-group1",
            "-o",
            burst_dir.to_str().unwrap(),
        ],
    );
    assert!(
        burst_res.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&burst_res.stderr)
    );
    let mut bursted: Vec<String> = std::fs::read_dir(&burst_dir)
        .expect("read burst dir")
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    bursted.sort();
    assert!(
        bursted.len() >= 5,
        "expected >= 5 bursted Group-1 PDFs, got {bursted:?}"
    );
    assert!(bursted[0].starts_with("001-") && bursted[0].ends_with(".pdf"));
    let first_bytes = std::fs::read(burst_dir.join(&bursted[0])).expect("read bursted pdf");
    assert!(first_bytes.starts_with(b"%PDF-"));

    // `--burst-group1` without `-o <dir>` is rejected cleanly.
    let no_out = run(&report, &["--saved", "--burst-group1"]);
    assert!(!no_out.status.success());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn worker_jsonl_mode_and_ufl_pack_work_end_to_end() {
    use std::io::Write as _;
    use std::process::Stdio;

    let Some(report) = subreport_saved_report() else {
        eprintln!("skipping: Top5USAsubCanada fixture not present");
        return;
    };
    let dir = temp_dir("worker");

    // 1. Write a minimal .rpt.kdl exercising SpellNumber + BarcodeC39 under --ufl-pack common.
    let ufl_kdl = dir.join("ufl_test.rpt.kdl");
    std::fs::write(
        &ufl_kdl,
        r#"report version=1 {
    page orientation=portrait paper=letter content-width=10800 content-height=14400 margin-left=720 margin-right=720 margin-top=720 margin-bottom=720
    database {
        table orders {
            column amount value-type=number short-name=amount long-name=orders.amount
            column code value-type=string short-name=code long-name=orders.code
        }
    }
    fields {
        formula Spelled value-type=string "SpellNumber({orders.amount})"
        formula Bar39 value-type=string "BarcodeC39({orders.code})"
    }
    layout {
        area Area1 kind=detail {
            section Details height=520 {
                field SpelledField x=0 y=0 w=8000 h=240 src="{@Spelled}" kind=formula
                field Bar39Field x=0 y=260 w=4000 h=240 src="{@Bar39}" kind=formula
            }
        }
    }
}
"#,
    )
    .expect("write ufl_test.rpt.kdl");

    let json_rows = dir.join("rows.json");
    std::fs::write(&json_rows, r#"[{"amount": 42.5, "code": "inv-7"}]"#).expect("write rows");

    // Without --ufl-pack common, stderr clearly names the unregistered UFL.
    let without_pack = run(
        &ufl_kdl,
        &["--json", json_rows.to_str().unwrap(), "-f", "csv"],
    );
    assert!(without_pack.status.success());
    let stderr_no_pack = String::from_utf8_lossy(&without_pack.stderr);
    assert!(
        stderr_no_pack.contains("unregistered UFL"),
        "expected clear UFL diagnostic without --ufl-pack common, got: {stderr_no_pack}"
    );

    // With --ufl-pack common, both SpellNumber and BarcodeC39 evaluate cleanly.
    let with_pack = run(
        &ufl_kdl,
        &[
            "--ufl-pack",
            "common",
            "--json",
            json_rows.to_str().unwrap(),
            "-f",
            "csv",
        ],
    );
    assert!(
        with_pack.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&with_pack.stderr)
    );
    let csv_out = String::from_utf8(with_pack.stdout).expect("utf8");
    assert!(
        csv_out.contains("Forty-Two Dollars and Fifty Cents") && csv_out.contains("*INV-7*"),
        "expected UFL shim outputs in CSV, got: {csv_out}"
    );

    // 2. Persistent JSON-lines worker handles multiple jobs (saved PDF, inline jsonData + UFL,
    //    page-sliced CSV, and a malformed request without crashing).
    let job1_out = dir.join("job1.pdf");
    let job2_out = dir.join("job2.csv");
    let job3_out = dir.join("job3.csv");
    let requests = [
        serde_json::json!({
            "id": "j1",
            "input": report.to_str().unwrap(),
            "output": job1_out.to_str().unwrap(),
            "mode": "saved",
            "pages": "2"
        })
        .to_string(),
        serde_json::json!({
            "id": "j2",
            "input": ufl_kdl.to_str().unwrap(),
            "output": job2_out.to_str().unwrap(),
            "format": "csv",
            "jsonData": [{"amount": 100.25, "code": "abc-9"}]
        })
        .to_string(),
        "{not valid json".to_string(),
        serde_json::json!({
            "id": "j3",
            "input": report.to_str().unwrap(),
            "output": job3_out.to_str().unwrap(),
            "mode": "saved",
            "format": "csv",
            "pages": "2"
        })
        .to_string(),
    ]
    .join("\n");

    let mut child = Command::new(RPT_RENDER)
        .args(["--worker", "--ufl-pack", "common", "-q"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn worker");
    child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(requests.as_bytes())
        .expect("write requests");
    let out = child.wait_with_output().expect("worker exits");
    assert!(
        out.status.success(),
        "worker failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let lines: Vec<serde_json::Value> = String::from_utf8(out.stdout)
        .expect("utf8 stdout")
        .lines()
        .map(|l| serde_json::from_str(l).expect("valid jsonl response"))
        .collect();
    assert_eq!(lines.len(), 4, "expected 4 JSONL responses: {lines:?}");

    assert_eq!(lines[0]["id"], "j1");
    assert_eq!(lines[0]["ok"], true);
    assert_eq!(lines[0]["pages"], 1);
    assert!(std::fs::read(&job1_out).unwrap().starts_with(b"%PDF-"));

    assert_eq!(lines[1]["id"], "j2");
    assert_eq!(lines[1]["ok"], true);
    let j2_csv = std::fs::read_to_string(&job2_out).unwrap();
    assert!(
        j2_csv.contains("One Hundred Dollars and Twenty-Five Cents") && j2_csv.contains("*ABC-9*")
    );

    assert_eq!(lines[2]["ok"], false);
    assert!(lines[2]["error"].as_str().unwrap().contains("invalid JSON"));

    assert_eq!(lines[3]["id"], "j3");
    assert_eq!(lines[3]["ok"], true);
    assert!(std::fs::read_to_string(&job3_out)
        .unwrap()
        .contains("Canadian Orders"));

    let _ = std::fs::remove_dir_all(&dir);
}
