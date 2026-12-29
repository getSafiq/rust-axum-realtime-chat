use futures_util::{SinkExt, StreamExt};
use rust_axum_realtime_chat::app::{build_router, AppState};
use rust_axum_realtime_chat::auth::JwtService;
use rust_axum_realtime_chat::hub::ChatHub;
use rust_axum_realtime_chat::models::{AuthResponse, ChatMessage, ClientEvent, Room, ServerEvent};
use rust_axum_realtime_chat::repository::{ChatRepository, InMemoryRepository, PostgresRepository};
use serde_json::json;
use std::net::SocketAddr;
use std::sync::Arc;
use tokio::net::TcpListener;
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message as WsMsg;

async fn spawn_test_server(repo: Arc<dyn ChatRepository>) -> SocketAddr {
    let state = Arc::new(AppState {
        repo,
        hub: Arc::new(ChatHub::new()),
        jwt: JwtService::new("integration-test-secret", 3600),
        max_message_len: 1024,
    });
    let app = build_router(state);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    addr
}

#[tokio::test]
async fn rest_auth_rooms_and_realtime_websocket_broadcast() {
    let addr = spawn_test_server(Arc::new(InMemoryRepository::new())).await;
    let base = format!("http://{addr}");
    let http = reqwest::Client::new();

    // Register two users
    let alice: AuthResponse = http
        .post(format!("{base}/api/auth/register"))
        .json(&json!({ "username": "alice", "password": "password123" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();

    let bob: AuthResponse = http
        .post(format!("{base}/api/auth/register"))
        .json(&json!({ "username": "bob", "password": "password123" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();

    // Alice creates a room
    let room: Room = http
        .post(format!("{base}/api/rooms"))
        .bearer_auth(&alice.token)
        .json(&json!({ "name": "general", "description": "Main engineering channel" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();

    // Both connect via WebSocket
    let (mut ws_alice, _) = connect_async(format!("ws://{addr}/ws?token={}", alice.token))
        .await
        .unwrap();
    let (mut ws_bob, _) = connect_async(format!("ws://{addr}/ws?token={}", bob.token))
        .await
        .unwrap();

    let join_json = serde_json::to_string(&ClientEvent::Join { room_id: room.id }).unwrap();
    ws_alice.send(WsMsg::Text(join_json.clone())).await.unwrap();
    let _ = ws_alice.next().await.unwrap().unwrap(); // alice joined

    ws_bob.send(WsMsg::Text(join_json)).await.unwrap();
    let _ = ws_bob.next().await.unwrap().unwrap(); // bob joined
    let _ = ws_alice.next().await.unwrap().unwrap(); // alice sees bob joined

    // Alice sends a chat message
    let msg_json = serde_json::to_string(&ClientEvent::Message {
        room_id: room.id,
        content: "Hello from Axum WebSockets!".to_string(),
    })
    .unwrap();
    ws_alice.send(WsMsg::Text(msg_json)).await.unwrap();

    // Bob receives the real-time broadcast
    let raw = ws_bob.next().await.unwrap().unwrap();
    let event: ServerEvent = serde_json::from_str(raw.to_text().unwrap()).unwrap();
    match event {
        ServerEvent::Message { message } => {
            assert_eq!(message.sender_username, "alice");
            assert_eq!(message.content, "Hello from Axum WebSockets!");
        }
        other => panic!("expected Message event, got {other:?}"),
    }

    // Verify message was persisted and is returned by history API
    let history: Vec<ChatMessage> = http
        .get(format!("{base}/api/rooms/{}/messages?limit=10", room.id))
        .bearer_auth(&bob.token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].content, "Hello from Axum WebSockets!");
}

#[tokio::test]
async fn rejects_unauthenticated_requests() {
    let addr = spawn_test_server(Arc::new(InMemoryRepository::new())).await;
    let http = reqwest::Client::new();
    let resp = http
        .get(format!("http://{addr}/api/rooms"))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), reqwest::StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn postgres_repository_end_to_end_when_database_url_present() {
    let Ok(db_url) = std::env::var("DATABASE_URL") else {
        // Skipped locally when no Postgres instance is configured; executed in CI.
        return;
    };
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(5)
        .connect(&db_url)
        .await
        .expect("connect to Postgres");
    let pg = PostgresRepository::new(pool);
    pg.run_migrations().await.expect("run migrations");

    let suffix = uuid::Uuid::new_v4().simple().to_string();
    let user = pg
        .create_user(&format!("pguser_{}", &suffix[..8]), "hashed_pw")
        .await
        .unwrap();
    let room = pg
        .create_room(
            &format!("pgroom_{}", &suffix[..8]),
            "Postgres test",
            user.id,
        )
        .await
        .unwrap();
    let saved = pg
        .save_message(room.id, user.id, &user.username, "Persisted in Postgres!")
        .await
        .unwrap();
    let history = pg.list_messages(room.id, 20).await.unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].id, saved.id);
    assert_eq!(history[0].content, "Persisted in Postgres!");
}
