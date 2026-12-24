# Multi-stage build otimizado com cargo-chef + Distroless (~25-40 MB)
FROM lukemathwalker/cargo-chef:latest-rust-1-slim-bookworm AS chef
WORKDIR /app

FROM chef AS planner
COPY . .
RUN cargo chef prepare --recipe-path recipe.json

FROM chef AS builder
COPY --from=planner /app/recipe.json recipe.json
RUN cargo chef cook --release --recipe-path recipe.json
COPY . .
RUN cargo build --release --locked --bin blog-turismo-api

# Runtime enxuto e sem shell/package manager (tls-rustls-ring-webpki: sem OpenSSL)
FROM gcr.io/distroless/cc-debian12 AS runtime
WORKDIR /app

COPY --from=builder /app/target/release/blog-turismo-api /app/blog-turismo-api

ENV HOST=0.0.0.0
ENV PORT=8000
EXPOSE 8000

HEALTHCHECK --interval=30s --timeout=5s --start-period=5s --retries=3 \
  CMD ["/app/blog-turismo-api", "healthcheck"]

ENTRYPOINT ["/app/blog-turismo-api"]
CMD ["serve"]
