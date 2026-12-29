use crate::app::AppState;
use crate::auth::{hash_password, verify_password, AuthUser};
use crate::error::{AppError, Result};
use crate::models::{
    AuthCredentials, AuthResponse, ClientEvent, CreateRoomRequest, MessageHistoryQuery, PublicUser,
    Room, ServerEvent,
};
use axum::extract::ws::{Message as WsMessage, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::Json;
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::json;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tracing::{debug, info, warn};
use uuid::Uuid;

pub async fn health() -> impl IntoResponse {
    Json(json!({ "status": "ok" }))
}

pub async fn metrics(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    Json(state.hub.metrics())
}

pub async fn register(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<AuthCredentials>,
) -> Result<(StatusCode, Json<AuthResponse>)> {
    let username = payload.username.trim();
    if username.len() < 3 || username.len() > 32 {
        return Err(AppError::BadRequest(
            "username must be between 3 and 32 characters".to_string(),
        ));
    }
    if payload.password.len() < 6 {
        return Err(AppError::BadRequest(
            "password must be at least 6 characters".to_string(),
        ));
    }

    let hash = hash_password(&payload.password)?;
    let user = state.repo.create_user(username, &hash).await?;
    let token = state.jwt.issue_token(user.id, &user.username)?;

    Ok((
        StatusCode::CREATED,
        Json(AuthResponse {
            token,
            user: PublicUser::from(user),
        }),
    ))
}

pub async fn login(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<AuthCredentials>,
) -> Result<Json<AuthResponse>> {
    let user = state
        .repo
        .find_user_by_username(payload.username.trim())
        .await?
        .ok_or_else(|| AppError::Unauthorized("invalid credentials".to_string()))?;

    if !verify_password(&payload.password, &user.password_hash) {
        return Err(AppError::Unauthorized("invalid credentials".to_string()));
    }

    let token = state.jwt.issue_token(user.id, &user.username)?;
    Ok(Json(AuthResponse {
        token,
        user: PublicUser::from(user),
    }))
}

pub async fn me(auth: AuthUser, State(state): State<Arc<AppState>>) -> Result<Json<PublicUser>> {
    let user = state
        .repo
        .find_user_by_id(auth.user_id)
        .await?
        .ok_or_else(|| AppError::NotFound("user not found".to_string()))?;
    Ok(Json(PublicUser::from(user)))
}

pub async fn list_rooms(
    _auth: AuthUser,
    State(state): State<Arc<AppState>>,
) -> Result<Json<Vec<Room>>> {
    let rooms = state.repo.list_rooms().await?;
    Ok(Json(rooms))
}

pub async fn create_room(
    auth: AuthUser,
    State(state): State<Arc<AppState>>,
    Json(payload): Json<CreateRoomRequest>,
) -> Result<(StatusCode, Json<Room>)> {
    let name = payload.name.trim();
    if name.len() < 2 || name.len() > 64 {
        return Err(AppError::BadRequest(
            "room name must be between 2 and 64 characters".to_string(),
        ));
    }
    let room = state
        .repo
        .create_room(name, payload.description.trim(), auth.user_id)
        .await?;
    Ok((StatusCode::CREATED, Json(room)))
}

pub async fn list_messages(
    _auth: AuthUser,
    Path(room_id): Path<Uuid>,
    Query(query): Query<MessageHistoryQuery>,
    State(state): State<Arc<AppState>>,
) -> Result<impl IntoResponse> {
    if state.repo.find_room_by_id(room_id).await?.is_none() {
        return Err(AppError::NotFound("room not found".to_string()));
    }
    let messages = state.repo.list_messages(room_id, query.limit).await?;
    Ok(Json(messages))
}

#[derive(Debug, Deserialize)]
pub struct WsQuery {
    pub token: String,
}

pub async fn ws_handler(
    ws: WebSocketUpgrade,
    Query(query): Query<WsQuery>,
    State(state): State<Arc<AppState>>,
) -> Result<impl IntoResponse> {
    let claims = state.jwt.verify_token(&query.token)?;
    let user = AuthUser {
        user_id: claims.sub,
        username: claims.username,
    };
    Ok(ws.on_upgrade(move |socket| handle_socket(socket, state, user)))
}

async fn handle_socket(socket: WebSocket, state: Arc<AppState>, user: AuthUser) {
    state.hub.client_connected();
    info!(user = %user.username, "websocket client connected");

    let (mut ws_tx, mut ws_rx) = socket.split();
    let (out_tx, mut out_rx) = mpsc::channel::<ServerEvent>(128);

    let writer_task = tokio::spawn(async move {
        while let Some(event) = out_rx.recv().await {
            if let Ok(text) = serde_json::to_string(&event) {
                if ws_tx.send(WsMessage::Text(text)).await.is_err() {
                    break;
                }
            }
        }
    });

    let mut subscriptions: HashMap<Uuid, JoinHandle<()>> = HashMap::new();

    while let Some(Ok(msg)) = ws_rx.next().await {
        match msg {
            WsMessage::Text(text) => {
                let parsed: std::result::Result<ClientEvent, _> = serde_json::from_str(&text);
                match parsed {
                    Ok(ClientEvent::Ping) => {
                        let _ = out_tx.send(ServerEvent::Pong).await;
                    }
                    Ok(ClientEvent::Join { room_id }) => {
                        match state.repo.find_room_by_id(room_id).await {
                            Ok(Some(_)) => {
                                if subscriptions.contains_key(&room_id) {
                                    continue;
                                }
                                let (mut rx, _online) =
                                    state.hub.join_room(room_id, &user.username);
                                let forward_tx = out_tx.clone();
                                let handle = tokio::spawn(async move {
                                    while let Ok(ev) = rx.recv().await {
                                        if forward_tx.send(ev).await.is_err() {
                                            break;
                                        }
                                    }
                                });
                                subscriptions.insert(room_id, handle);
                            }
                            Ok(None) => {
                                let _ = out_tx
                                    .send(ServerEvent::Error {
                                        message: "room not found".to_string(),
                                    })
                                    .await;
                            }
                            Err(e) => {
                                warn!(error = %e, "room lookup failed");
                            }
                        }
                    }
                    Ok(ClientEvent::Leave { room_id }) => {
                        if let Some(handle) = subscriptions.remove(&room_id) {
                            handle.abort();
                            state.hub.leave_room(room_id, &user.username);
                        }
                    }
                    Ok(ClientEvent::Typing { room_id, is_typing }) => {
                        if subscriptions.contains_key(&room_id) {
                            state.hub.broadcast(
                                room_id,
                                ServerEvent::Typing {
                                    room_id,
                                    username: user.username.clone(),
                                    is_typing,
                                },
                            );
                        }
                    }
                    Ok(ClientEvent::Message { room_id, content }) => {
                        let trimmed = content.trim();
                        if !subscriptions.contains_key(&room_id) {
                            let _ = out_tx
                                .send(ServerEvent::Error {
                                    message: "join the room before sending messages".to_string(),
                                })
                                .await;
                            continue;
                        }
                        if trimmed.is_empty() || trimmed.len() > state.max_message_len {
                            let _ = out_tx
                                .send(ServerEvent::Error {
                                    message: format!(
                                        "message length must be 1..={} characters",
                                        state.max_message_len
                                    ),
                                })
                                .await;
                            continue;
                        }
                        match state
                            .repo
                            .save_message(room_id, user.user_id, &user.username, trimmed)
                            .await
                        {
                            Ok(saved) => {
                                state
                                    .hub
                                    .broadcast(room_id, ServerEvent::Message { message: saved });
                            }
                            Err(e) => {
                                warn!(error = %e, "failed to persist chat message");
                                let _ = out_tx
                                    .send(ServerEvent::Error {
                                        message: "failed to save message".to_string(),
                                    })
                                    .await;
                            }
                        }
                    }
                    Err(e) => {
                        debug!(error = %e, "invalid client websocket payload");
                        let _ = out_tx
                            .send(ServerEvent::Error {
                                message: format!("invalid payload: {e}"),
                            })
                            .await;
                    }
                }
            }
            WsMessage::Close(_) => break,
            _ => {}
        }
    }

    for (room_id, handle) in subscriptions {
        handle.abort();
        state.hub.leave_room(room_id, &user.username);
    }
    drop(out_tx);
    let _ = writer_task.await;
    state.hub.client_disconnected();
    info!(user = %user.username, "websocket client disconnected");
}
