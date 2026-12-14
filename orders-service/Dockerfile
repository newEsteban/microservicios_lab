# ---- build ----
# Nota: en un proyecto real fija la versión exacta (ej. rust:1.8x-slim-bookworm).
FROM rust:1-slim-bookworm AS build
WORKDIR /app
# 1) Compilar solo dependencias con un main vacío -> capa cacheada por Docker
COPY Cargo.toml Cargo.lock* ./
RUN mkdir src && echo 'fn main() {}' > src/main.rs && cargo build --release && rm -rf src
# 2) Compilar el código real
COPY src ./src
RUN touch src/main.rs && cargo build --release

# ---- runtime ----
FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl \
    && rm -rf /var/lib/apt/lists/* && useradd -r -u 10001 app
COPY --from=build /app/target/release/orders-service /usr/local/bin/orders-service
USER app
EXPOSE 8080
HEALTHCHECK --interval=10s --timeout=3s --retries=5 CMD curl -fsS http://127.0.0.1:8080/health || exit 1
ENTRYPOINT ["orders-service"]
