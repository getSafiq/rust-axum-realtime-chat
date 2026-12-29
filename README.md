# rust-axum-realtime-chat

[![CI](https://github.com/getSafiq/rust-axum-realtime-chat/actions/workflows/ci.yml/badge.svg)](https://github.com/getSafiq/rust-axum-realtime-chat/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/Rust-2021-orange.svg)](https://www.rust-lang.org/)

A production-structured realtime chat server built in Rust with **Axum WebSockets**, **Tokio**, **JWT + Argon2 authentication**, room-based pub/sub presence, and **SQLx + PostgreSQL** persistence (plus a zero-DB in-memory mode for fast local prototyping and testing).

## Why / Benefits

- **High-Concurrency Real-Time Messaging:** Powered by Tokio and `DashMap` + `tokio::sync::broadcast` channels for lock-free room fan-out with minimal memory per connection.
- **Secure Authentication Out of the Box:** Passwords are salted and hashed with **Argon2id**, and both REST endpoints and WebSocket upgrades authenticate via signed **JWTs**.
- **Clean Storage Abstraction:** Run against PostgreSQL with automatic SQLx migrations in production and CI, or omit `DATABASE_URL` to launch immediately with the in-memory store.
- **Observability & Graceful Shutdown:** Structured `tracing` logs (compact or JSON), `/health` and `/metrics` endpoints, and graceful `Ctrl+C` connection draining.

## Use Cases

- **In-app team & customer support chat:** Embed real-time room messaging with persistent history inside SaaS applications.
- **Collaborative live workspaces:** Power comment streams, live room presence rosters, and typing indicators.
- **Microservice WebSocket gateway reference:** Clean Rust/Axum blueprint for authenticated bidirectional WebSockets backed by PostgreSQL.

## Who It's For

- Backend & full-stack engineers building real-time WebSocket services in Rust
- Teams migrating Node.js/Socket.IO chat backends to low-latency, memory-safe Rust
- Developers looking for a tested Axum + SQLx + JWT + WebSocket architecture

## Features

- User registration (`POST /api/auth/register`), login (`POST /api/auth/login`), and profile (`GET /api/auth/me`)
- Room creation (`POST /api/rooms`), listing (`GET /api/rooms`), and paginated message history (`GET /api/rooms/:id/messages`)
- Authenticated WebSocket endpoint (`GET /ws?token=<jwt>`) with JSON event protocol:
  - `join`, `leave`, `message`, `typing`, `ping`
  - Real-time `user_joined`, `user_left` (with live online roster), `message`, `typing`, `pong`, and `error` events
- Automatic SQLx PostgreSQL migrations on startup (`migrations/001_init.sql`)
- Health (`/health`) and real-time hub metrics (`/metrics`) endpoints
- Multi-stage `Dockerfile` and `docker-compose.yml` with PostgreSQL 16 healthcheck

## Architecture

```mermaid
flowchart LR
    Client[Web / Mobile Clients] -->|REST + Bearer JWT| API[Axum REST Handlers]
    Client -->|WebSocket /ws?token=JWT| WS[Axum WS Handler]
    API --> Auth[Argon2 + JWT Service]
    API --> Repo[ChatRepository Trait]
    WS --> Auth
    WS --> Hub[ChatHub: DashMap + Broadcast Channels]
    WS --> Repo
    Repo --> PG[(PostgreSQL via SQLx)]
    Repo --> Mem[(InMemoryRepository for Dev/Test)]
```

## Tech Stack

- **Web & WebSockets:** `axum` (0.7, `ws`), `tower-http`
- **Async Runtime:** `tokio`, `futures-util`
- **Database:** `sqlx` (0.8, PostgreSQL, Rustls, compile-safe migrations)
- **Auth & Security:** `argon2`, `jsonwebtoken`
- **Concurrency & Logging:** `dashmap`, `tracing`, `tracing-subscriber`

## Quick Start

### Local (In-Memory Dev Mode — Zero Setup)

```bash
git clone https://github.com/getSafiq/rust-axum-realtime-chat.git
cd rust-axum-realtime-chat
cargo run
# Server listens on http://0.0.0.0:8080
```

### Docker Compose (App + PostgreSQL 16)

```bash
docker compose up --build
```

## API & WebSocket Reference

### REST Endpoints

| Method | Path | Auth | Description |
| --- | --- | --- | --- |
| `GET` | `/health` | Public | Liveness check (`{"status":"ok"}`) |
| `GET` | `/metrics` | Public | Active rooms, connected clients, broadcast count |
| `POST` | `/api/auth/register` | Public | Register user (`username`, `password`) → JWT |
| `POST` | `/api/auth/login` | Public | Login user → JWT |
| `GET` | `/api/auth/me` | Bearer JWT | Current authenticated user |
| `GET` | `/api/rooms` | Bearer JWT | List all chat rooms |
| `POST` | `/api/rooms` | Bearer JWT | Create room (`name`, `description`) |
| `GET` | `/api/rooms/:id/messages?limit=50` | Bearer JWT | Fetch recent messages for a room |

### WebSocket Protocol (`ws://localhost:8080/ws?token=<JWT>`)

Client -> Server JSON frames:

```json
{ "type": "join", "room_id": "550e8400-e29b-41d4-a716-446655440000" }
{ "type": "message", "room_id": "550e8400-e29b-41d4-a716-446655440000", "content": "Hello team!" }
{ "type": "typing", "room_id": "550e8400-e29b-41d4-a716-446655440000", "is_typing": true }
{ "type": "leave", "room_id": "550e8400-e29b-41d4-a716-446655440000" }
{ "type": "ping" }
```

## Configuration

| Environment Variable | Default | Description |
| --- | --- | --- |
| `HOST` | `0.0.0.0` | Bind host address |
| `PORT` | `8080` | Listening TCP port |
| `DATABASE_URL` | *(unset -> in-memory)* | PostgreSQL connection string |
| `JWT_SECRET` | `dev-insecure-...` | HMAC secret for signing JWTs (**set in prod**) |
| `JWT_EXPIRY_SECS` | `86400` | Access token lifetime in seconds |
| `MAX_MESSAGE_LEN` | `4096` | Maximum chat message length in bytes |
| `LOG_JSON` | `false` | Emit structured JSON logs when `true` |
| `RUST_LOG` | `info` | Tracing filter directive |

## Testing

```bash
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --all-targets
```

When `DATABASE_URL` is set (as in GitHub Actions CI with the PostgreSQL 16 service container), the test suite also runs migrations and verifies `PostgresRepository` end-to-end.

## Project Structure

```text
rust-axum-realtime-chat/
├── migrations/
│   └── 001_init.sql         # PostgreSQL schema for users, rooms, messages
├── src/
│   ├── app.rs               # AppState and Axum router construction
│   ├── auth.rs              # Argon2id password hashing, JWT service, AuthUser extractor
│   ├── config.rs            # Environment variable configuration
│   ├── error.rs             # AppError -> JSON HTTP status mapping
│   ├── hub.rs               # Concurrent room broadcast & presence hub
│   ├── lib.rs               # Public library exports
│   ├── main.rs              # Server bootstrap & graceful shutdown
│   ├── models.rs            # Domain structs & WebSocket event enums
│   ├── repository.rs        # ChatRepository trait + Postgres & InMemory impls
│   └── routes.rs            # REST & WebSocket handlers
├── tests/
│   └── integration_tests.rs
├── Cargo.toml
├── Dockerfile
├── docker-compose.yml
└── README.md
```

## Roadmap

- [ ] Cursor-based message pagination (`before=<message_id>`)
- [ ] Redis Pub/Sub adapter for horizontal multi-instance scaling
- [ ] Per-user WebSocket rate limiting (token bucket)
- [ ] Direct messages (1:1 private channels) and read receipts

## Contributing

Contributions are warmly welcome! Whether you want to add Redis Pub/Sub scaling, improve WebSocket error handling, add Prometheus metrics, or write more tests, we'd love to work with you.

- Read our [Contributing Guide](CONTRIBUTING.md) for local setup and PR conventions.
- Check out open [`good first issue`](https://github.com/getSafiq/rust-axum-realtime-chat/labels/good%20first%20issue) tickets to get started.
- Participation is governed by our [Code of Conduct](CODE_OF_CONDUCT.md).

## License

Licensed under the [MIT License](LICENSE).

## Author

**MD. Safiqul Islam Sumon**
- GitHub: [https://github.com/getSafiq](https://github.com/getSafiq)
- LinkedIn: [https://www.linkedin.com/in/safiqul-islam-sumon/](https://www.linkedin.com/in/safiqul-islam-sumon/)
