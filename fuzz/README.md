# rpt-forge Fuzzing Harness

Standalone [`cargo-fuzz`](https://github.com/rust-fuzz/cargo-fuzz) (libFuzzer) workspace exercising the untrusted-input
parsers in `rpt-forge`. It carries its own `[workspace]` table so root `cargo test` / `clippy` / `doc` / `deny` never
pull in `libfuzzer-sys` or require nightly Rust.

## Targets

| Target | Crate | What it exercises |
| --- | --- | --- |
| `fuzz_rpt_reader` | `rpt-reader` | OLE2/CFBF container, decryption, inflation, record tree, field tables, and model building on arbitrary `.rpt` bytes |
| `fuzz_formula` | `rpt-formula` | Crystal and Basic syntax lexing, parsing, semantic validation, and evaluation on arbitrary formula text |
| `fuzz_metafile` | `metafile` | EMF, embedded EMF+ (GDI+), and WMF vector stream decoding on arbitrary bytes |

## Running Locally

Requires a **nightly** Rust toolchain, `cargo-fuzz`, and a platform supported by libFuzzer (Linux or macOS; on Windows,
use WSL):

```sh
rustup toolchain install nightly
cargo install cargo-fuzz --locked

# Run a target for 60 seconds with the same limits as CI
cargo +nightly fuzz run fuzz_rpt_reader -- -max_total_time=60 -max_len=262144 -timeout=10 -rss_limit_mb=2048
cargo +nightly fuzz run fuzz_formula    -- -max_total_time=60 -max_len=262144 -timeout=10 -rss_limit_mb=2048
cargo +nightly fuzz run fuzz_metafile   -- -max_total_time=60 -max_len=262144 -timeout=10 -rss_limit_mb=2048
```

### Seeding `fuzz_rpt_reader`

Seed `fuzz/corpus/fuzz_rpt_reader/` with the committed fixtures before running:

```sh
mkdir -p fuzz/corpus/fuzz_rpt_reader
find tests/fixtures/reports -type f -name '*.rpt' -exec cp {} fuzz/corpus/fuzz_rpt_reader/ \;
```

### Reproducing a crash artifact

```sh
cargo +nightly fuzz run <target> fuzz/artifacts/<target>/<crash-file>
```

## CI

[`.github/workflows/fuzz.yml`](../.github/workflows/fuzz.yml) runs all three targets weekly on Sundays, on PRs/pushes
touching `fuzz/**`, and on manual `workflow_dispatch` (configurable `seconds` input), uploading crash artifacts on
failure.
