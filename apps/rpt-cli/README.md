# rpt-cli (`rpt`)

Command-line inspector, validator, exporter, and byte-level hygiene tool for Crystal Reports (`.rpt`) files.

## Build

```sh
cargo build --release -p rpt-cli
```

The binary lands at `target/release/rpt` (`target/release/rpt.exe` on Windows).

## Common Commands

```sh
rpt inspect report.rpt              # Crystal version, summary info, streams, coverage
rpt inputs report.rpt               # parameters, prompt groups, and data sources
rpt sql report.rpt                  # generated join SELECT, Add Command SQL, and SQL expressions
rpt formulas report.rpt             # static check every formula across main + subreports (exits 1 on error)
rpt saved report.rpt                # inspect embedded saved-data schema and rows
rpt json-dump report.rpt out.json   # exhaustive deterministic JSON export (L1 regression surface)
rpt kdl report.rpt out.kdl          # sparse, human-readable KDL export with picture sidecars
rpt anonymize report.rpt clean.rpt  # strip authoring metadata into a round-tripped .rpt
rpt tree report.rpt                 # annotated record tree
rpt dump report.rpt --type Formula  # low-level byte/field-table workbench
```

Run `rpt <command> --help` for scoped flag help, or see the full CLI reference in
[`docs/reader/03-cli.md`](../../docs/reader/03-cli.md).

## Security & Stewardship

See [SECURITY.md](https://github.com/BlueBlock/rpt-forge/blob/main/SECURITY.md#ownership--supply-chain-stewardship) for vulnerability reporting and my ownership & supply-chain stewardship commitments (not for sale, public notice before maintainer changes, CI-attested releases, and SSH-signed commits/tags).
