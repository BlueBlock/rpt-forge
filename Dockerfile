# syntax=docker/dockerfile:1

# Build stage: compile fully static musl binaries for the target architecture.
#
# Pinned to the crate's MSRV; combined with the committed Cargo.lock this makes
# the build reproducible (same compiler + same dependency versions).
#
# Targets Linux musl (`x86_64` or `aarch64`) so the binaries are statically linked
# and depend on no system libraries — letting the final image be `scratch`.
FROM rust:1.95-slim-bookworm@sha256:d7482085ff5b415f84dba5647ae71606650bdef00db7aeb69f4b3d170c3e4082 AS builder
ARG TARGETARCH=amd64
WORKDIR /src

# The SQLite driver bundles C, so a musl C toolchain is required despite the rest
# of the tree being pure Rust. `cc` looks for the target-prefixed name first.
RUN set -eux; \
    case "${TARGETARCH}" in \
      amd64) RUST_TARGET="x86_64-unknown-linux-musl" ;; \
      arm64) RUST_TARGET="aarch64-unknown-linux-musl" ;; \
      *) echo "unsupported TARGETARCH: ${TARGETARCH}" >&2; exit 1 ;; \
    esac; \
    echo "${RUST_TARGET}" > /tmp/rust-target; \
    rustup target add "${RUST_TARGET}"; \
    apt-get update; \
    apt-get install -y --no-install-recommends musl-tools; \
    rm -rf /var/lib/apt/lists/*

COPY . .

# Build with cached cargo registry and target directories for fast rebuilds. The
# target dir is a cache mount (not persisted in the layer), so copy the finished
# binaries out to /out where the final stage can pick them up.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    set -eux; \
    RUST_TARGET="$(cat /tmp/rust-target)"; \
    cargo build --release --target "${RUST_TARGET}" -p rpt-cli -p rpt-render-cli -p rpt-mcp --features rpt-render-cli/db-mssql; \
    mkdir -p /out; \
    cp "target/${RUST_TARGET}/release/rpt" \
       "target/${RUST_TARGET}/release/rpt-render" \
       "target/${RUST_TARGET}/release/rpt-mcp" /out/

# Prebuilt runtime stage used by CI (`--target runtime-prebuilt`) to package the
# already-built, stripped, and SLSA-attested Linux musl release binaries into a
# multi-arch (`linux/amd64`, `linux/arm64`) `scratch` image with zero QEMU emulation.
# Local `docker build .` skips this stage and uses the default `runtime` stage below.
FROM scratch AS runtime-prebuilt
ARG TARGETARCH

COPY dist/${TARGETARCH}/rpt dist/${TARGETARCH}/rpt-render dist/${TARGETARCH}/rpt-mcp /usr/local/bin/
COPY ca-certificates.crt /etc/ssl/certs/ca-certificates.crt
COPY LICENSE THIRD-PARTY-NOTICES.md /usr/local/share/licenses/rpt-forge/

LABEL org.opencontainers.image.source="https://github.com/BlueBlock/rpt-forge" \
      org.opencontainers.image.licenses="MPL-2.0"

ENV PATH=/usr/local/bin
WORKDIR /data
USER 10001:10001

CMD ["rpt", "--help"]

# Default runtime stage for local `docker build .`: nothing but the binaries.
FROM scratch AS runtime

# Static binaries, so no libc, shell, or package manager is needed.
COPY --from=builder /out/rpt /out/rpt-render /out/rpt-mcp /usr/local/bin/

# `scratch` has no trust store, and the PostgreSQL driver verifies the server certificate against the OS
# roots whenever it uses TLS. Without a CA bundle every TLS connection fails verification, so carry the
# builder's (Debian ca-certificates) at the path rustls-native-certs probes first.
COPY --from=builder /etc/ssl/certs/ca-certificates.crt /etc/ssl/certs/ca-certificates.crt

# The binaries link every dependency and embed the bundled fonts, so the image redistributes them
# and owes their notices. `scratch` has no shell to read these with — they are here so that whoever
# redistributes the image can extract them (`docker cp`) and satisfy the same conditions.
COPY --from=builder /src/LICENSE /src/THIRD-PARTY-NOTICES.md /usr/local/share/licenses/rpt-forge/

# MPL-2.0 §3.2(a) asks that a recipient of the executable form be told how to obtain the source. The
# image carries no README to say so, so the label says it.
LABEL org.opencontainers.image.source="https://github.com/BlueBlock/rpt-forge" \
      org.opencontainers.image.licenses="MPL-2.0"

ENV PATH=/usr/local/bin
WORKDIR /data
USER 10001:10001

# `rpt` is the inspection/export CLI; `rpt-render` renders a report; `rpt-mcp` runs the stdio MCP
# server. Override the command to run any of them, e.g.:
#   docker run --rm -v "$PWD:/data" IMAGE rpt inspect report.rpt
#   docker run --rm -v "$PWD:/data" IMAGE rpt json-dump report.rpt out.json
#   docker run --rm -v "$PWD:/data" IMAGE rpt-render report.rpt -o out.pdf
#   docker run --rm -i -v "$PWD:/data" IMAGE rpt-mcp
CMD ["rpt", "--help"]
