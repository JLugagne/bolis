# syntax=docker/dockerfile:1.7
FROM rust:1-bookworm AS builder

WORKDIR /workspace

RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates git pkg-config \
    && rm -rf /var/lib/apt/lists/*

RUN rustup component add rustfmt clippy llvm-tools-preview

ENV CARGO_HOME=/cache/cargo
ENV CARGO_TARGET_DIR=/workspace/target

COPY Cargo.toml Cargo.lock* ./
COPY src ./src

RUN cargo build --release

FROM debian:bookworm-slim AS runtime

RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates git \
    && rm -rf /var/lib/apt/lists/*

COPY --from=builder /workspace/target/release/bolis /usr/local/bin/bolis

WORKDIR /workspace
ENTRYPOINT ["bolis"]
CMD ["--help"]

FROM gcr.io/distroless/cc-debian12:nonroot AS distroless

LABEL org.opencontainers.image.source="https://github.com/JLugagne/bolis"
LABEL org.opencontainers.image.description="Deterministic freshness enforcement and structural skeleton for repository discovery documents"
LABEL org.opencontainers.image.licenses="MIT"

COPY --from=builder /workspace/target/release/bolis /usr/local/bin/bolis

WORKDIR /workspace
ENTRYPOINT ["/usr/local/bin/bolis"]
CMD ["--help"]
