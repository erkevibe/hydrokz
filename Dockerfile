FROM rust:1-slim-bookworm AS builder

WORKDIR /app

COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY migrations ./migrations
COPY templates ./templates
COPY static ./static

RUN cargo build --release -p hydrokz-web

FROM debian:bookworm-slim

RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /app

COPY --from=builder /app/target/release/hydrokz-web /usr/local/bin/hydrokz-web
COPY static ./static
COPY templates ./templates

EXPOSE 8080

ENV BIND_ADDR=0.0.0.0:8080
ENV STATIC_DIR=/app/static

CMD ["hydrokz-web"]
