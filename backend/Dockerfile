FROM rust:1-bookworm AS builder
WORKDIR /app

COPY Cargo.toml Cargo.lock ./
RUN mkdir -p src && printf 'fn main() {}\n' > src/main.rs && printf '' > src/lib.rs
RUN cargo build --release --bin umstieg-backend || true

COPY src ./src
RUN touch src/lib.rs src/main.rs && cargo build --release --bin umstieg-backend

FROM debian:bookworm-slim AS runtime
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl && rm -rf /var/lib/apt/lists/*
RUN useradd --create-home --uid 10001 umstieg

COPY --from=builder /app/target/release/umstieg-backend /usr/local/bin/umstieg-backend
RUN mkdir -p /data/quorium /data/datasets && chown -R umstieg:umstieg /data

USER umstieg
WORKDIR /app

ENV UMSTIEG_HTTP_BIND=0.0.0.0:8080
ENV UMSTIEG_QUORIUM_BIND=0.0.0.0:9100
ENV UMSTIEG_DATA_DIR=/data/quorium
ENV UMSTIEG_CLEAN_DIR=/data/datasets/current/clean
ENV UMSTIEG_SNAPSHOT_DIR=/data/datasets/current

EXPOSE 8080 9100

ENTRYPOINT ["/usr/local/bin/umstieg-backend"]
