FROM node:24-bookworm-slim AS frontend
WORKDIR /app
COPY apps/web/package*.json ./
RUN npm ci
COPY apps/web ./
RUN npm run build

FROM rust:1.89-bookworm AS builder
WORKDIR /app
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY migrations ./migrations
RUN cargo build --release --locked -p vigil-cli

FROM debian:bookworm-slim
WORKDIR /app
COPY --from=builder /app/target/release/vigil-cli /usr/local/bin/vigil
COPY --from=frontend /app/dist ./crates/vigil-web/static
COPY migrations ./migrations
COPY data ./data
COPY demo ./demo
COPY scripts ./scripts
RUN mkdir -p /data /app/data
EXPOSE 8080
CMD ["vigil", "--db-path", "/data/vigil_data", "--incident-db", "/data/vigil.db", "daemon", "--port", "8080"]
