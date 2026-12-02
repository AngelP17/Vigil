FROM rust:1.89-bookworm AS builder
WORKDIR /app
COPY . .
RUN cargo build --release --locked -p vigil-cli

FROM debian:bookworm-slim
WORKDIR /app
COPY --from=builder /app/target/release/vigil-cli /usr/local/bin/vigil
COPY migrations ./migrations
COPY crates/vigil-web/static ./crates/vigil-web/static
COPY data ./data
COPY demo ./demo
COPY scripts ./scripts
EXPOSE 8080
# Global flags must come before the subcommand.
CMD ["vigil", "--db-path", "/data/vigil_data", "--incident-db", "/data/vigil.db", "daemon", "--port", "8080"]
