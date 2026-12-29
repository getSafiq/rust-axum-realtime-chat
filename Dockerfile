# syntax=docker/dockerfile:1
FROM rust:1-slim AS builder
WORKDIR /app
COPY Cargo.toml ./
COPY migrations ./migrations
COPY src ./src
RUN cargo build --release --bin chat-server

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates && rm -rf /var/lib/apt/lists/*
COPY --from=builder /app/target/release/chat-server /usr/local/bin/chat-server
EXPOSE 8080
ENV HOST=0.0.0.0 PORT=8080
ENTRYPOINT ["chat-server"]
