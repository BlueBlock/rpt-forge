# solstice-seed

Deterministic seed-database generator for the synthetic **Solstice Energy & Grid Systems (`SOL`)** render-test corpus.

Emits portable SQL (DDL + batched multi-row `INSERT`s) targeting PostgreSQL or SQLite from a single fixed ChaCha8 PRNG
seed (`0x53_4f_4c_53_54_49_43_45`, `"SOLSTICE"`). Running it twice with the same arguments produces byte-identical
output on every platform.

## Usage

```sh
# Regenerate the committed small-tier PostgreSQL seed
cargo run -p solstice-seed --release -- --tier small --dialect postgres --out tests/solstice/sql/solstice.sql

# Emit SQLite SQL for local lightweight testing
cargo run -p solstice-seed -- --tier small --dialect sqlite --out solstice.sqlite.sql

# Generate the large (~1M telemetry_event rows) performance tier on demand
cargo run -p solstice-seed --release -- --tier large --dialect postgres --out /tmp/solstice_large.sql

# Regenerate the frozen DDL snapshot checked by unit tests
cargo run -p solstice-seed -- --ddl-only --dialect postgres --out apps/solstice-seed/schema.sql
```

See [`tests/solstice/SCHEMA.md`](../../tests/solstice/SCHEMA.md) for the full table and column contract.
