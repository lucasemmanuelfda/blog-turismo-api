# Multi-stage build otimizado com cargo-chef + Distroless (~25-40 MB)
# Bases pinadas por digest (tag@sha256, índice multi-arch) — atualização
# via Dependabot (ecossistema docker). Digest conferido via registry API
# em 2026-12-28.
FROM lukemathwalker/cargo-chef:latest-rust-1-slim-bookworm@sha256:102fc157a5c220cd0894f7f71f4133b12530b28e44d657c6c3ff3ddbe6fb7913 AS chef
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
FROM gcr.io/distroless/cc-debian12:latest@sha256:e5d81ddde149641e2a9ba55be4545bc125c67de07508b03ba4c22e6eb0ded5aa AS runtime
WORKDIR /app

COPY --from=builder --chown=65532:65532 /app/target/release/blog-turismo-api /app/blog-turismo-api

ENV HOST=0.0.0.0
ENV PORT=8000
# Usuário nonroot (distroless "nonroot" = UID/GID 65532) não escreve em /app;
# os únicos arquivos locais da app (espelho best-effort de memória e cache de
# tendências — a fonte da verdade é o Postgres) vão para /tmp, gravável.
ENV MEMORY_FILE=/tmp/blog-memory.json
ENV TOPICS_CACHE_FILE=/tmp/trends-cache.json
EXPOSE 8000

USER 65532:65532

HEALTHCHECK --interval=30s --timeout=5s --start-period=5s --retries=3 \
  CMD ["/app/blog-turismo-api", "healthcheck"]

ENTRYPOINT ["/app/blog-turismo-api"]
CMD ["serve"]
