# The project

Documentation about rpt-forge itself rather than about the format or a pipeline: where the code lives, and how to build
and test it. Read this if you are working *on* rpt-forge rather than *with* it.

Read front to back:

1. [The codebase](codebase.md) — the crates and modules, what each contains, and why the boundaries are where they are.
2. [Building](building.md) — toolchain and MSRV policy, the feature flags and why there are so few, targets, the four
   test layers and how to bless them, the database-backed corpus, and what CI gates a release.
3. [Solstice corpus requirements](solstice-corpus-requirements.md) — schema contract, sanitization gate, visual style
   guide, and 36-report phased matrix for the **Solstice Energy & Grid Systems** synthetic reporting corpus.
4. [Roadmap](roadmap.md) — the laser-focused mission, scope gate, non-goals, and prioritized plan for high-fidelity
   `.rpt` runtime parity and open-format migration tooling (`.rpt.kdl`, JSON, SQL, and `rpt-mcp`).
5. [Performance benchmarks](benchmarks.md) — release-mode profiling on Solstice `R07` (`small` vs. `large` ~1M rows)
   and persistent `--worker` batch throughput.

---

← [Documentation index](../README.md) · **Start here:** [The codebase](codebase.md) →
