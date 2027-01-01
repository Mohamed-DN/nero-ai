# =============================================================================
# NERO AI v6.0 — Multi-Stage OCI / Podman Containerfile (100% Pure-Rust OS)
# Compiles all 7 Rust binaries across 13 workspace crates (`nero-apid`,
# `nero-oracle-collector`, `nero-tool-gatewayd`, `nero-gpu-managerd`, `nero-model-routerd`, `nero`,
# `nero-rust-arena`) into a minimal rootless Debian Trixie image (non-root UID 10001).
# =============================================================================

FROM docker.io/library/rust:1-slim-trixie AS builder

ENV CARGO_HTTP_MULTIPLEXING=false
WORKDIR /src
COPY Cargo.toml Cargo.lock SOUL.md llms.txt ./
COPY crates ./crates
COPY evaluations ./evaluations
COPY site ./site

RUN cargo build --locked --release --workspace --bins

FROM docker.io/library/debian:trixie-slim AS runtime

RUN apt-get update -qq \
    && apt-get install -y --no-install-recommends ca-certificates curl openssh-client \
    && rm -rf /var/lib/apt/lists/* \
    && groupadd --gid 10001 nero \
    && useradd --uid 10001 --gid 10001 --create-home --shell /usr/sbin/nologin nero

COPY --from=builder /src/target/release/nero-apid /usr/local/bin/nero-apid
COPY --from=builder /src/target/release/nero-oracle-collector /usr/local/bin/nero-oracle-collector
COPY --from=builder /src/target/release/nero-tool-gatewayd /usr/local/bin/nero-tool-gatewayd
COPY --from=builder /src/target/release/nero-gpu-managerd /usr/local/bin/nero-gpu-managerd
COPY --from=builder /src/target/release/nero-model-routerd /usr/local/bin/nero-model-routerd
COPY --from=builder /src/target/release/nero-cli /usr/local/bin/nero
COPY --from=builder /src/target/release/nero-rust-arena /usr/local/bin/nero-rust-arena
COPY --chown=10001:10001 skills /app/skills
RUN mkdir -p /app/skills/learned && chown -R 10001:10001 /app/skills

ENV NERO_SKILLS_DIR=/app/skills

USER 10001:10001
WORKDIR /home/nero
EXPOSE 8000 8090 8091 8092

ENTRYPOINT ["/usr/local/bin/nero-apid"]
