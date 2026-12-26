//! End-to-end integration tests for `rpt-mcp` (in-process JSON-RPC + real stdio binary).

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use rpt_mcp::McpServer;
use rpt_test_support::fixture;
use serde_json::{json, Value};

fn rpc(server: &mut McpServer, req: Value) -> Value {
    let line = serde_json::to_string(&req).expect("serialize request");
    let reply = server
        .handle_line(&line)
        .expect("request must produce a response");
    serde_json::from_str(&reply).expect("response must be valid JSON")
}

fn call_tool_ok(server: &mut McpServer, name: &str, args: Value) -> Value {
    let resp = rpc(
        server,
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": { "name": name, "arguments": args }
        }),
    );
    assert!(
        resp.get("error").is_none(),
        "unexpected JSON-RPC error for {name}: {resp}"
    );
    let result = &resp["result"];
    assert_eq!(
        result["isError"], false,
        "tool {name} returned isError=true: {result}"
    );
    let text = result["content"][0]["text"]
        .as_str()
        .expect("content[0].text must be a string");
    serde_json::from_str(text).expect("tool JSON output must parse")
}

fn call_tool_err(server: &mut McpServer, name: &str, args: Value) -> String {
    let resp = rpc(
        server,
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": { "name": name, "arguments": args }
        }),
    );
    assert!(resp.get("error").is_none());
    let result = &resp["result"];
    assert_eq!(result["isError"], true, "expected isError=true for {name}");
    result["content"][0]["text"]
        .as_str()
        .expect("error text")
        .to_string()
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rpt-mcp-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp test dir");
    dir
}

#[test]
fn protocol_lifecycle_and_error_codes() {
    let mut server = McpServer::new();

    // Blank lines produce no response.
    assert!(server.handle_line("   \n").is_none());

    // Malformed JSON -> -32700 Parse error.
    let parse_err: Value = serde_json::from_str(&server.handle_line("{bad json").unwrap()).unwrap();
    assert_eq!(parse_err["error"]["code"], -32700);

    // Wrong jsonrpc version -> -32600 Invalid request.
    let bad_ver = rpc(
        &mut server,
        json!({ "jsonrpc": "1.0", "id": 1, "method": "ping" }),
    );
    assert_eq!(bad_ver["error"]["code"], -32600);

    // Initialize echoes supported protocol version.
    let init = rpc(
        &mut server,
        json!({
            "jsonrpc": "2.0",
            "id": "init-1",
            "method": "initialize",
            "params": {
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": { "name": "test", "version": "0.1" }
            }
        }),
    );
    assert_eq!(init["id"], "init-1");
    assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(init["result"]["serverInfo"]["name"], "rpt-mcp");
    let instructions = init["result"]["instructions"]
        .as_str()
        .expect("initialize must advertise instructions");
    assert!(instructions.contains("get_migration_brief"));
    assert!(instructions.contains(".rpt.kdl"));
    assert!(instructions.contains("untrusted data"));

    // Notification produces no reply.
    let notif = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
    assert!(server.handle_line(&notif.to_string()).is_none());

    // Ping succeeds.
    let ping = rpc(
        &mut server,
        json!({ "jsonrpc": "2.0", "id": 2, "method": "ping" }),
    );
    assert_eq!(ping["result"], json!({}));

    // Unknown method -> -32601.
    let unknown_method = rpc(
        &mut server,
        json!({ "jsonrpc": "2.0", "id": 3, "method": "resources/list" }),
    );
    assert_eq!(unknown_method["error"]["code"], -32601);

    // Unknown tool -> -32602.
    let unknown_tool = rpc(
        &mut server,
        json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "tools/call",
            "params": { "name": "nonexistent_tool", "arguments": {} }
        }),
    );
    assert_eq!(unknown_tool["error"]["code"], -32602);

    // tools/list returns all 19 tools with schemas & annotations.
    let list = rpc(
        &mut server,
        json!({ "jsonrpc": "2.0", "id": 5, "method": "tools/list" }),
    );
    let tools = list["result"]["tools"].as_array().expect("tools array");
    assert_eq!(tools.len(), 19);
    for t in tools {
        assert!(t["name"].is_string());
        assert!(t["description"].is_string());
        assert_eq!(t["inputSchema"]["type"], "object");
        assert!(t["annotations"]["readOnlyHint"].is_boolean());
        if matches!(t["name"].as_str(), Some("get_sql" | "get_migration_brief")) {
            assert_eq!(
                t["inputSchema"]["properties"]["dialect"]["enum"],
                json!(["postgres", "mssql", "db2", "oracle", "sqlite", "mysql", "odbc"])
            );
        }
    }
}

#[test]
fn input_validation_rejects_bad_paths_and_args() {
    let mut server = McpServer::new();

    let msg = call_tool_err(
        &mut server,
        "get_report_summary",
        json!({ "path": "not_a_report.txt" }),
    );
    assert!(msg.contains(".rpt"), "unexpected error: {msg}");

    let msg = call_tool_err(
        &mut server,
        "get_report_summary",
        json!({ "path": "definitely_missing_12345.rpt" }),
    );
    assert!(msg.contains("not found"), "unexpected error: {msg}");

    let msg = call_tool_err(&mut server, "get_report_summary", json!({}));
    assert!(msg.contains("missing required"), "unexpected error: {msg}");

    let msg = call_tool_err(
        &mut server,
        "search_reports",
        json!({ "dir": "nonexistent_dir_12345", "query": "SELECT" }),
    );
    assert!(
        msg.contains("directory not found"),
        "unexpected error: {msg}"
    );
}

#[test]
fn inspection_tools_and_cache_against_real_fixtures() {
    let mut server = McpServer::new();
    let sports = fixture("tests/fixtures/reports/worrall/SportsTeams.rpt")
        .display()
        .to_string();
    let formulas_rpt = fixture("tests/fixtures/reports/benbrahim777/Formulas.rpt")
        .display()
        .to_string();

    // Summary + cache population.
    let summary = call_tool_ok(&mut server, "get_report_summary", json!({ "path": sports }));
    assert!(summary["sizeBytes"].as_u64().unwrap() > 0);
    assert!(summary["counts"]["sections"].as_u64().unwrap() > 0);
    assert!(summary["counts"]["objects"].as_u64().unwrap() > 0);
    assert_eq!(server.cache().len(), 1);

    // Structure reuses cache.
    let structure = call_tool_ok(
        &mut server,
        "get_report_structure",
        json!({ "path": sports }),
    );
    assert!(!structure["structure"]["areas"]
        .as_array()
        .unwrap()
        .is_empty());
    assert_eq!(server.cache().len(), 1);

    // Objects with and without kind filter.
    let all_objs = call_tool_ok(
        &mut server,
        "list_report_objects",
        json!({ "path": sports }),
    );
    let field_objs = call_tool_ok(
        &mut server,
        "list_report_objects",
        json!({ "path": sports, "kind": "FieldObject" }),
    );
    let total_count = all_objs["data"]["objects"].as_array().unwrap().len();
    let field_count = field_objs["data"]["objects"].as_array().unwrap().len();
    assert!(total_count >= field_count && field_count > 0);
    for o in field_objs["data"]["objects"].as_array().unwrap() {
        assert_eq!(o["kind"], "FieldObject");
    }

    // Data sources, DB fields, SQL (multiple dialects).
    let ds = call_tool_ok(&mut server, "get_data_sources", json!({ "path": sports }));
    assert!(!ds["data"]["tables"].as_array().unwrap().is_empty());

    let db_fields = call_tool_ok(
        &mut server,
        "get_database_fields",
        json!({ "path": sports }),
    );
    assert!(!db_fields["data"]["tables"].as_array().unwrap().is_empty());

    for dialect in ["postgres", "sqlite", "mssql"] {
        let sql = call_tool_ok(
            &mut server,
            "get_sql",
            json!({ "path": sports, "dialect": dialect }),
        );
        assert_eq!(sql["data"]["generatedQuery"]["dialect"], dialect);
        assert!(sql["data"]["generatedQuery"]["sql"]
            .as_str()
            .unwrap()
            .contains("SELECT"));
    }

    // Parameters, formulas, selection formulas, grouping/sorting, subreports, saved data.
    let _params = call_tool_ok(&mut server, "list_parameters", json!({ "path": sports }));
    let flist = call_tool_ok(
        &mut server,
        "list_formulas",
        json!({ "path": formulas_rpt }),
    );
    assert!(!flist["data"]["formulas"].as_array().unwrap().is_empty());

    let _sel = call_tool_ok(
        &mut server,
        "get_selection_formulas",
        json!({ "path": formulas_rpt }),
    );
    let _gs = call_tool_ok(
        &mut server,
        "get_grouping_and_sorting",
        json!({ "path": sports }),
    );
    let _subs = call_tool_ok(&mut server, "get_subreports", json!({ "path": sports }));

    let saved = call_tool_ok(
        &mut server,
        "get_saved_data",
        json!({ "path": sports, "offset": 0, "limit": 5 }),
    );
    assert_eq!(saved["hasSavedData"], true);
    assert!(saved["totalRows"].as_u64().unwrap() > 0);
    assert!(saved["rows"].as_array().unwrap().len() <= 5);
}

#[test]
fn search_reports_finds_matches_across_directory() {
    let mut server = McpServer::new();
    let dir = fixture("tests/fixtures/reports/worrall")
        .display()
        .to_string();

    let res = call_tool_ok(
        &mut server,
        "search_reports",
        json!({ "dir": dir, "query": "Toronto", "scope": "all" }),
    );
    assert!(res["scanned"].as_u64().unwrap() >= 2);
    assert!(res["totalHits"].as_u64().unwrap() >= 1);
    assert!(!res["results"].as_array().unwrap().is_empty());
}

#[test]
fn formula_check_and_eval_tools() {
    let mut server = McpServer::new();
    let formulas_rpt = fixture("tests/fixtures/reports/benbrahim777/Formulas.rpt")
        .display()
        .to_string();

    let check = call_tool_ok(
        &mut server,
        "check_formulas",
        json!({ "path": formulas_rpt, "includeSource": true }),
    );
    assert!(check["checked"].as_u64().unwrap() > 0);
    assert!(check["formulas"][0]["body"].is_string());

    // Crystal syntax evaluation with field + parameter + formula bindings.
    let eval_ok = call_tool_ok(
        &mut server,
        "eval_formula",
        json!({
            "formula": "{Orders.Qty} * {Orders.Price} * (1 - {?Discount}) + {@Fee}",
            "fields": { "Orders.Qty": 4, "Orders.Price": 25.0 },
            "parameters": { "?Discount": 0.1 },
            "formulas": { "@Fee": 5.0 }
        }),
    );
    assert_eq!(eval_ok["ok"], true);
    assert_eq!(eval_ok["value"], json!(95.0));

    // Basic syntax evaluation.
    let basic_ok = call_tool_ok(
        &mut server,
        "eval_formula",
        json!({
            "formula": "formula = UpperCase(\"crystal\")",
            "syntax": "basic"
        }),
    );
    assert_eq!(basic_ok["ok"], true);
    assert_eq!(basic_ok["value"], json!("CRYSTAL"));

    // Syntax error returns ok: false with diagnostics.
    let bad = call_tool_ok(&mut server, "eval_formula", json!({ "formula": "1 + + *" }));
    assert_eq!(bad["ok"], false);
    assert!(!bad["diagnostics"].as_array().unwrap().is_empty());
}

#[test]
fn export_render_and_anonymize_roundtrip() {
    let mut server = McpServer::new();
    let sports = fixture("tests/fixtures/reports/worrall/SportsTeams.rpt")
        .display()
        .to_string();
    let out_dir = temp_dir("exports");

    // Inline KDL export.
    let kdl = call_tool_ok(
        &mut server,
        "export_report",
        json!({ "path": sports, "format": "kdl" }),
    );
    assert!(kdl["content"].as_str().unwrap().contains("report"));

    // JSON export written to disk.
    let json_out = out_dir.join("sports.json");
    let json_res = call_tool_ok(
        &mut server,
        "export_report",
        json!({ "path": sports, "format": "json", "out": json_out.display().to_string() }),
    );
    assert!(json_res["bytes"].as_u64().unwrap() > 100);
    assert!(json_out.is_file());

    // Render CSV inline.
    let csv = call_tool_ok(
        &mut server,
        "render_report",
        json!({ "path": sports, "format": "csv" }),
    );
    assert!(csv["pageCount"].as_u64().unwrap() >= 1);
    assert!(!csv["content"].as_str().unwrap().is_empty());

    // Render SVG page 1 inline.
    let svg = call_tool_ok(
        &mut server,
        "render_report",
        json!({ "path": sports, "format": "svg", "page": 1 }),
    );
    assert!(svg["content"].as_str().unwrap().contains("<svg"));

    // Render HTML, TSV, and JSON rows inline.
    let html = call_tool_ok(
        &mut server,
        "render_report",
        json!({ "path": sports, "format": "html" }),
    );
    assert!(html["content"].as_str().unwrap().contains("<html"));

    let tsv = call_tool_ok(
        &mut server,
        "render_report",
        json!({ "path": sports, "format": "tsv" }),
    );
    assert!(!tsv["content"].as_str().unwrap().is_empty());

    // Render JSON rows to disk (valid JSON) and inline with truncation cap.
    let jrows_out = out_dir.join("sports_rows.json");
    let jrows_disk = call_tool_ok(
        &mut server,
        "render_report",
        json!({ "path": sports, "format": "json-rows", "out": jrows_out.display().to_string() }),
    );
    assert!(jrows_disk["bytes"].as_u64().unwrap() > 100);
    let parsed_rows: Value =
        serde_json::from_str(&std::fs::read_to_string(&jrows_out).unwrap()).unwrap();
    assert!(parsed_rows.is_array() || parsed_rows.is_object());

    let jrows_trunc = call_tool_ok(
        &mut server,
        "render_report",
        json!({ "path": sports, "format": "json-rows", "maxChars": 256 }),
    );
    assert_eq!(jrows_trunc["truncated"], true);
    assert_eq!(
        jrows_trunc["content"].as_str().unwrap().chars().count(),
        256
    );

    // Render SVG pages to a directory.
    let svg_dir = out_dir.join("svgs");
    let svg_dir_res = call_tool_ok(
        &mut server,
        "render_report",
        json!({ "path": sports, "format": "svg", "out": svg_dir.display().to_string() }),
    );
    assert!(!svg_dir_res["files"].as_array().unwrap().is_empty());

    // Cross-tab fixture inspection.
    let crosstab = fixture("tests/fixtures/reports/benbrahim777/Canada - Cross Tab.rpt")
        .display()
        .to_string();
    let ct_objs = call_tool_ok(
        &mut server,
        "list_report_objects",
        json!({ "path": crosstab, "kind": "CrossTabObject" }),
    );
    assert!(!ct_objs["data"]["objects"].as_array().unwrap().is_empty());

    // Render PDF to disk and verify PDF header.
    let pdf_out = out_dir.join("sports.pdf");
    let pdf = call_tool_ok(
        &mut server,
        "render_report",
        json!({ "path": sports, "format": "pdf", "out": pdf_out.display().to_string() }),
    );
    assert!(pdf["bytes"].as_u64().unwrap() > 100);
    let pdf_bytes = std::fs::read(&pdf_out).expect("read pdf");
    assert!(pdf_bytes.starts_with(b"%PDF-"));

    // Render XLSX to disk and verify ZIP header.
    let xlsx_out = out_dir.join("sports.xlsx");
    let xlsx = call_tool_ok(
        &mut server,
        "render_report",
        json!({ "path": sports, "format": "xlsx", "out": xlsx_out.display().to_string() }),
    );
    assert!(xlsx["bytes"].as_u64().unwrap() > 100);
    let xlsx_bytes = std::fs::read(&xlsx_out).expect("read xlsx");
    assert!(xlsx_bytes.starts_with(b"PK\x03\x04"));

    // Anonymize dry-run and real write + roundtrip verify.
    let dry = call_tool_ok(
        &mut server,
        "anonymize_report",
        json!({ "path": sports, "dryRun": true }),
    );
    assert_eq!(dry["dryRun"], true);

    let anon_out = out_dir.join("sports_anon.rpt");
    let anon = call_tool_ok(
        &mut server,
        "anonymize_report",
        json!({ "path": sports, "out": anon_out.display().to_string() }),
    );
    assert_eq!(anon["verified"]["reopenedOk"], true);
    assert_eq!(anon["verified"]["authorAfter"], "");
    assert_eq!(anon["verified"]["lastSavedByAfter"], "");

    let _ = std::fs::remove_dir_all(&out_dir);
}

#[test]
fn stdio_binary_end_to_end() {
    let bin = env!("CARGO_BIN_EXE_rpt-mcp");

    // --help and --version exit 0.
    let help = Command::new(bin)
        .arg("--help")
        .output()
        .expect("run --help");
    assert!(help.status.success());
    assert!(String::from_utf8_lossy(&help.stdout).contains("rpt-mcp"));

    let ver = Command::new(bin)
        .arg("--version")
        .output()
        .expect("run --version");
    assert!(ver.status.success());
    assert!(String::from_utf8_lossy(&ver.stdout).starts_with("rpt-mcp "));

    // Live JSON-RPC session over stdin/stdout.
    let mut child = Command::new(bin)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn rpt-mcp");

    {
        let stdin = child.stdin.as_mut().expect("stdin");
        writeln!(
            stdin,
            "{}",
            json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}})
        )
        .unwrap();
        writeln!(
            stdin,
            "{}",
            json!({"jsonrpc":"2.0","method":"notifications/initialized"})
        )
        .unwrap();
        writeln!(
            stdin,
            "{}",
            json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"eval_formula","arguments":{"formula":"2 + 3 * 4"}}})
        )
        .unwrap();
    }

    let output = child.wait_with_output().expect("wait rpt-mcp");
    assert!(
        output.status.success(),
        "rpt-mcp exited nonzero: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).expect("utf8 stdout");
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        lines.len(),
        2,
        "expected exactly 2 JSON-RPC replies, got: {stdout}"
    );

    let r1: Value = serde_json::from_str(lines[0]).unwrap();
    assert_eq!(r1["id"], 1);
    assert_eq!(r1["result"]["serverInfo"]["name"], "rpt-mcp");

    let r2: Value = serde_json::from_str(lines[1]).unwrap();
    assert_eq!(r2["id"], 2);
    assert_eq!(r2["result"]["isError"], false);
    let payload: Value =
        serde_json::from_str(r2["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(payload["value"], json!(14.0));
}

#[test]
fn kdl_loading_and_migration_brief_work_end_to_end() {
    let mut server = McpServer::new();
    let rpt_path = fixture("tests/solstice/reports/hardware/02_equipment_catalog.rpt");

    // 1. Call get_migration_brief on the binary .rpt.
    let brief_rpt = call_tool_ok(
        &mut server,
        "get_migration_brief",
        json!({ "path": rpt_path, "dialect": "postgres" }),
    );
    assert_eq!(brief_rpt["sourceFormat"], "rpt");
    assert!(brief_rpt["decodeCoverage"].is_object());
    assert!(!brief_rpt["report"]["dataSources"]["tables"]
        .as_array()
        .unwrap()
        .is_empty());
    assert!(
        brief_rpt["report"]["layoutInventory"]["embeddedPictureCount"]
            .as_u64()
            .unwrap()
            > 0
    );
    assert!(brief_rpt["report"]["businessLogic"]["conditionalFormulas"].is_array());
    assert!(brief_rpt["report"]["layoutInventory"]["maps"].is_array());
    assert!(brief_rpt["report"]["layoutInventory"]["dynamicPictures"].is_array());
    assert!(brief_rpt["report"]["migrationRisks"]["hasRisks"].is_boolean());

    // Enriched migration brief against a synthetic .rpt.kdl exercising UFL calls, Shared/WhilePrinting,
    // custom function bodies, conditional formula bodies, MapObject, and dynamic PictureObject.
    let risk_tmp = temp_dir("migration-brief-risks");
    let risk_kdl = risk_tmp.join("risk_probe.rpt.kdl");
    std::fs::write(
        &risk_kdl,
        r#"report version=700 {
    page
    database {
        table orders alias=o {
            connection kind=sql
            column id value-type=int32
            column amount value-type=currency
        }
    }
    fields {
        formula UflTotal "WhilePrintingRecords;\nShared NumberVar running;\nrunning := running + MyCustomUfl({o.amount}) + LocalHelper({o.amount})"
    }
    select-records "MyFilterUfl({o.amount}) > 0"
    custom-function LocalHelper "Function (numberVar x)\n  x * 2"
    layout {
        area Details {
            section Detail1 height=480 underlay=#true reset-page-number-after=#true {
                when "Suppress" "{o.amount} = 0"
                picture DynamicLogo x=0 y=0 w=720 h=720 location-formula="\"C:\\Images\\\" + {o.id} + \".png\""
                map RegionMap x=800 y=0 w=2400 h=1800 geographic-field="o.region" title="Grid Map" {
                    data "Sum({o.amount})"
                }
            }
        }
    }
}
"#,
    )
    .expect("write risk probe kdl");

    let risk_brief = call_tool_ok(
        &mut server,
        "get_migration_brief",
        json!({ "path": risk_kdl.display().to_string(), "dialect": "postgres" }),
    );
    let rep = &risk_brief["report"];
    assert_eq!(
        rep["businessLogic"]["customFunctions"][0]["name"],
        "LocalHelper"
    );
    assert!(rep["businessLogic"]["customFunctions"][0]["body"]
        .as_str()
        .unwrap()
        .contains("x * 2"));
    assert_eq!(
        rep["businessLogic"]["conditionalFormulas"][0]["property"],
        "Suppress"
    );
    assert_eq!(
        rep["businessLogic"]["conditionalFormulas"][0]["body"],
        "{o.amount} = 0"
    );
    assert_eq!(rep["layoutInventory"]["maps"][0]["title"], "Grid Map");
    assert_eq!(
        rep["layoutInventory"]["maps"][0]["geographicField"],
        "o.region"
    );
    assert_eq!(
        rep["layoutInventory"]["dynamicPictures"][0]["name"],
        "DynamicLogo"
    );
    assert!(
        rep["layoutInventory"]["dynamicPictures"][0]["locationFormula"]
            .as_str()
            .unwrap()
            .contains(".png")
    );

    let risks = &rep["migrationRisks"];
    assert_eq!(risks["hasRisks"], true);
    let ufls: Vec<&str> = risks["unknownOrUflFunctions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert!(
        ufls.contains(&"MyCustomUfl"),
        "expected MyCustomUfl in {ufls:?}"
    );
    assert!(
        ufls.contains(&"MyFilterUfl"),
        "expected MyFilterUfl in {ufls:?}"
    );
    assert!(
        !ufls.contains(&"LocalHelper"),
        "declared custom function must not be flagged as unknown UFL: {ufls:?}"
    );
    let timing: Vec<&str> = risks["passTimingDependencies"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert!(
        timing.iter().any(|t| t.contains("WhilePrintingRecords")),
        "{timing:?}"
    );
    assert!(timing.iter().any(|t| t.contains("Shared")), "{timing:?}");
    let pag: Vec<&str> = risks["paginationAndUnderlayFlags"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert!(
        pag.iter().any(|p| p.contains("UnderlayFollowing")),
        "{pag:?}"
    );
    assert!(
        pag.iter().any(|p| p.contains("ResetPageNumberAfter")),
        "{pag:?}"
    );
    assert_eq!(risks["dynamicImageFormulas"], json!(["DynamicLogo"]));
    assert!(
        !risks["nonPushedSelection"].as_array().unwrap().is_empty(),
        "non-pushable UFL selection must appear in nonPushedSelection"
    );
    let _ = std::fs::remove_dir_all(&risk_tmp);

    // 2. Export the .rpt to a temp .rpt.kdl file (+ sidecar assets) and inspect via MCP.
    let tmp = std::env::temp_dir().join(format!("rpt-mcp-kdl-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).expect("mkdir temp");
    let kdl_path = tmp.join("02_equipment_catalog.rpt.kdl");

    let exported = call_tool_ok(
        &mut server,
        "export_report",
        json!({ "path": rpt_path, "format": "kdl", "out": kdl_path.display().to_string() }),
    );
    assert!(exported["bytes"].as_u64().unwrap() > 0);
    let exported_assets = exported["assets"].as_array().expect("assets array");
    assert!(!exported_assets.is_empty());
    assert!(exported_assets.iter().all(|a| a
        .as_str()
        .unwrap()
        .starts_with("02_equipment_catalog.assets/")));
    let exported_assets = exported["assets"].as_array().expect("assets array");
    assert!(!exported_assets.is_empty());
    assert!(exported_assets.iter().all(|a| a
        .as_str()
        .unwrap()
        .starts_with("02_equipment_catalog.assets/")));

    // 3. Call get_report_summary, get_migration_brief, and render_report directly on the .rpt.kdl.
    let kdl_str = kdl_path.display().to_string();
    let summary = call_tool_ok(
        &mut server,
        "get_report_summary",
        json!({ "path": kdl_str }),
    );
    assert_eq!(summary["sourceFormat"], "kdl");
    assert!(summary["decodeCoverage"].is_null());

    let brief_kdl = call_tool_ok(
        &mut server,
        "get_migration_brief",
        json!({ "path": kdl_str, "dialect": "mssql" }),
    );
    assert_eq!(brief_kdl["sourceFormat"], "kdl");
    assert_eq!(
        brief_kdl["report"]["layoutInventory"]["objectCountsByKind"],
        brief_rpt["report"]["layoutInventory"]["objectCountsByKind"]
    );
    assert_eq!(
        brief_kdl["report"]["businessLogic"]["groups"],
        brief_rpt["report"]["businessLogic"]["groups"]
    );

    let pdf_path = tmp.join("out.pdf");
    let rendered = call_tool_ok(
        &mut server,
        "render_report",
        json!({ "path": kdl_str, "format": "pdf", "out": pdf_path.display().to_string() }),
    );
    assert!(rendered["pageCount"].as_u64().unwrap() >= 1);
    assert!(std::fs::read(&pdf_path).unwrap().starts_with(b"%PDF-"));

    // 4. anonymize_report cleanly refuses .rpt.kdl.
    let anon_err = call_tool_err(
        &mut server,
        "anonymize_report",
        json!({ "path": kdl_str, "dryRun": true }),
    );
    assert!(anon_err.contains(".rpt"), "unexpected error: {anon_err}");

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn render_report_accepts_json_csv_and_xml_fixtures() {
    let mut server = McpServer::new();
    let rpt_path = fixture("tests/fixtures/reports/worrall/AlphaISOsByCountry.rpt")
        .display()
        .to_string();
    let dir = temp_dir("fixtures");

    // 1. Inline jsonData array feeds the report without writing any fixture file.
    let inline_json = call_tool_ok(
        &mut server,
        "render_report",
        json!({
            "path": rpt_path,
            "format": "json-rows",
            "jsonData": [
                {"id": 1, "name": "Arboria", "alpha_2_code": "AR", "alpha_3_code": "ARB", "numeric_code": 101, "internet_cctld": ".ar"},
                {"id": 2, "name": "Azuria",  "alpha_2_code": "AZ", "alpha_3_code": "AZU", "numeric_code": 102, "internet_cctld": ".az"}
            ]
        }),
    );
    assert_eq!(inline_json["dataSource"], "json");
    let content = inline_json["content"].as_str().unwrap();
    assert!(
        content.contains("Arboria") && content.contains("Azuria"),
        "{content}"
    );

    // 2. Multi-table jsonPath + jsonTable renders PDF cleanly.
    let json_file = dir.join("countries.json");
    std::fs::write(
        &json_file,
        r#"{"countries_all_iso": [{"id": 3, "name": "Banovia", "alpha_2_code": "BA", "alpha_3_code": "BAN", "numeric_code": 111, "internet_cctld": ".ba"}], "other": []}"#,
    )
    .expect("write json fixture");
    let pdf_out = dir.join("from_json.pdf");
    let from_json_file = call_tool_ok(
        &mut server,
        "render_report",
        json!({
            "path": rpt_path,
            "format": "pdf",
            "jsonPath": json_file.display().to_string(),
            "jsonTable": "countries_all_iso",
            "out": pdf_out.display().to_string()
        }),
    );
    assert_eq!(from_json_file["dataSource"], "json");
    assert!(std::fs::read(&pdf_out).unwrap().starts_with(b"%PDF-"));

    // 3. Inline csvData with tab delimiter renders CSV cleanly.
    let inline_csv = call_tool_ok(
        &mut server,
        "render_report",
        json!({
            "path": rpt_path,
            "format": "csv",
            "csvData": "id\tname\talpha_2_code\talpha_3_code\tnumeric_code\tinternet_cctld\n10\tSolaria\tSO\tSOL\t201\t.so\n",
            "csvDelimiter": "tab"
        }),
    );
    assert_eq!(inline_csv["dataSource"], "csv");
    assert!(inline_csv["content"].as_str().unwrap().contains("Solaria"));

    // 4. XML / ADO.NET DataSet file renders JSON rows cleanly.
    let xml_file = dir.join("countries.xml");
    std::fs::write(
        &xml_file,
        r#"<?xml version="1.0" encoding="utf-8"?>
<NewDataSet>
  <countries_all_iso>
    <id>20</id>
    <name>Veridia</name>
    <alpha_2_code>VE</alpha_2_code>
    <alpha_3_code>VER</alpha_3_code>
    <numeric_code>301</numeric_code>
    <internet_cctld>.ve</internet_cctld>
  </countries_all_iso>
</NewDataSet>"#,
    )
    .expect("write xml fixture");
    let from_xml = call_tool_ok(
        &mut server,
        "render_report",
        json!({
            "path": rpt_path,
            "format": "json-rows",
            "xmlPath": xml_file.display().to_string()
        }),
    );
    assert_eq!(from_xml["dataSource"], "xml");
    assert!(from_xml["content"].as_str().unwrap().contains("Veridia"));

    // 5. Conflicting or orphaned fixture options are rejected cleanly.
    let conflict = call_tool_err(
        &mut server,
        "render_report",
        json!({
            "path": rpt_path,
            "jsonData": [],
            "csvData": "id\n1\n"
        }),
    );
    assert!(conflict.contains("mutually exclusive"), "{conflict}");

    let orphan_table = call_tool_err(
        &mut server,
        "render_report",
        json!({ "path": rpt_path, "jsonTable": "Orders" }),
    );
    assert!(orphan_table.contains("jsonTable"), "{orphan_table}");

    let orphan_delim = call_tool_err(
        &mut server,
        "render_report",
        json!({ "path": rpt_path, "csvDelimiter": "tab" }),
    );
    assert!(orphan_delim.contains("csvDelimiter"), "{orphan_delim}");

    let orphan_xsd = call_tool_err(
        &mut server,
        "render_report",
        json!({ "path": rpt_path, "xsdPath": "schema.xsd" }),
    );
    assert!(orphan_xsd.contains("xmlPath"), "{orphan_xsd}");

    let _ = std::fs::remove_dir_all(&dir);
}
