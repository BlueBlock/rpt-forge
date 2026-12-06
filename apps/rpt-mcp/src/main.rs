//! `rpt-mcp` — stdio Model Context Protocol (MCP) server for Crystal Reports `.rpt` files.

#![forbid(unsafe_code)]

use std::process::ExitCode;

const VERSION: &str = concat!("rpt-mcp ", env!("CARGO_PKG_VERSION"));

const USAGE: &str = concat!(
    "rpt-mcp ",
    env!("CARGO_PKG_VERSION"),
    " — pure-Rust MCP server for Crystal Reports (.rpt) files

Serves the Model Context Protocol (MCP) over stdio (newline-delimited JSON-RPC 2.0).
Backed directly by rpt-forge: no SAP Crystal Reports runtime, no Windows, no .NET SDK.

USAGE:
    rpt-mcp              start the stdio MCP server
    rpt-mcp -h | --help  show this help and exit
    rpt-mcp -V | --version
                         show version and exit

MCP CLIENT CONFIG EXAMPLE:
    {
      \"mcpServers\": {
        \"rpt-forge\": {
          \"command\": \"rpt-mcp\",
          \"args\": []
        }
      }
    }
"
);

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        print!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    if args.iter().any(|a| a == "-V" || a == "--version") {
        println!("{VERSION}");
        return ExitCode::SUCCESS;
    }
    if !args.is_empty() {
        eprintln!("rpt-mcp: unexpected argument(s): {}", args.join(" "));
        eprintln!("run `rpt-mcp --help` for usage");
        return ExitCode::from(2);
    }

    eprintln!("{VERSION} listening on stdio");
    if let Err(err) = rpt_mcp::run_stdio() {
        eprintln!("rpt-mcp fatal I/O error: {err}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
