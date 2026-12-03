# syntax=docker/dockerfile:1
# Build from the repository root:
#   docker build -f infra/relay/Dockerfile -t taskrx-relay:latest .

FROM rust:1-bookworm AS builder

WORKDIR /src

# Copy only the Rust crates needed for taskrx-relay so host target/ dirs are excluded.
COPY packages/core/Cargo.toml packages/core/Cargo.lock packages/core/
COPY packages/core/src packages/core/src
COPY apps/relay/Cargo.toml apps/relay/Cargo.lock apps/relay/
COPY apps/relay/src apps/relay/src

RUN cd /src/apps/relay && cargo build --release --locked --bin taskrx-relay

FROM debian:bookworm-slim AS runtime

RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl sqlite3 \
    && rm -rf /var/lib/apt/lists/* \
    && groupadd --system --gid 10001 taskrx \
    && useradd --system --uid 10001 --gid taskrx --home-dir /data --shell /usr/sbin/nologin taskrx \
    && mkdir -p /data \
    && chown -R taskrx:taskrx /data

COPY --from=builder /src/apps/relay/target/release/taskrx-relay /usr/local/bin/taskrx-relay

USER 10001:10001
WORKDIR /data

ENV RELAY_LISTEN_ADDR=0.0.0.0:8080
ENV RELAY_DB_PATH=/data/relay.db
ENV TMPDIR=/tmp

EXPOSE 8080

HEALTHCHECK --interval=15s --timeout=3s --start-period=5s --retries=3 \
  CMD curl -fsS http://127.0.0.1:8080/health || exit 1

ENTRYPOINT ["/usr/local/bin/taskrx-relay"]
CMD ["serve"]
