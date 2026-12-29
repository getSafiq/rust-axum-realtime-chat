use crate::auth::JwtService;
use crate::hub::ChatHub;
use crate::repository::ChatRepository;
use crate::routes;
use axum::routing::{get, post};
use axum::Router;
use std::sync::Arc;
use tower_http::cors::{Any, CorsLayer};
use tower_http::trace::TraceLayer;

/// Shared application state injected into Axum handlers.
pub struct AppState {
    pub repo: Arc<dyn ChatRepository>,
    pub hub: Arc<ChatHub>,
    pub jwt: JwtService,
    pub max_message_len: usize,
}

/// Construct the Axum router with REST API, WebSocket, health, and metrics routes.
pub fn build_router(state: Arc<AppState>) -> Router {
    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods(Any)
        .allow_headers(Any);

    Router::new()
        .route("/health", get(routes::health))
        .route("/metrics", get(routes::metrics))
        .route("/api/auth/register", post(routes::register))
        .route("/api/auth/login", post(routes::login))
        .route("/api/auth/me", get(routes::me))
        .route(
            "/api/rooms",
            get(routes::list_rooms).post(routes::create_room),
        )
        .route("/api/rooms/:room_id/messages", get(routes::list_messages))
        .route("/ws", get(routes::ws_handler))
        .with_state(state)
        .layer(cors)
        .layer(TraceLayer::new_for_http())
}
