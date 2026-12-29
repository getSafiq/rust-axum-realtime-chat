use crate::error::{AppError, Result};
use crate::models::{ChatMessage, Room, User};
use async_trait::async_trait;
use chrono::Utc;
use sqlx::{PgPool, Row};
use std::collections::HashMap;
use std::sync::RwLock;
use uuid::Uuid;

/// Storage abstraction implemented by PostgreSQL (SQLx) and an in-memory backend for local/unit tests.
#[async_trait]
pub trait ChatRepository: Send + Sync {
    async fn create_user(&self, username: &str, password_hash: &str) -> Result<User>;
    async fn find_user_by_username(&self, username: &str) -> Result<Option<User>>;
    async fn find_user_by_id(&self, id: Uuid) -> Result<Option<User>>;

    async fn create_room(&self, name: &str, description: &str, created_by: Uuid) -> Result<Room>;
    async fn list_rooms(&self) -> Result<Vec<Room>>;
    async fn find_room_by_id(&self, id: Uuid) -> Result<Option<Room>>;

    async fn save_message(
        &self,
        room_id: Uuid,
        sender_id: Uuid,
        sender_username: &str,
        content: &str,
    ) -> Result<ChatMessage>;
    async fn list_messages(&self, room_id: Uuid, limit: i64) -> Result<Vec<ChatMessage>>;
}

/// PostgreSQL persistence backed by SQLx connection pool.
#[derive(Clone)]
pub struct PostgresRepository {
    pool: PgPool,
}

impl PostgresRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn run_migrations(&self) -> Result<()> {
        sqlx::migrate!("./migrations")
            .run(&self.pool)
            .await
            .map_err(|e| AppError::Internal(format!("migration failed: {e}")))
    }
}

#[async_trait]
impl ChatRepository for PostgresRepository {
    async fn create_user(&self, username: &str, password_hash: &str) -> Result<User> {
        let id = Uuid::new_v4();
        let created_at = Utc::now();
        let res = sqlx::query(
            "INSERT INTO users (id, username, password_hash, created_at) VALUES ($1, $2, $3, $4)",
        )
        .bind(id)
        .bind(username)
        .bind(password_hash)
        .bind(created_at)
        .execute(&self.pool)
        .await;

        match res {
            Ok(_) => Ok(User {
                id,
                username: username.to_string(),
                password_hash: password_hash.to_string(),
                created_at,
            }),
            Err(sqlx::Error::Database(db_err)) if db_err.is_unique_violation() => Err(
                AppError::Conflict(format!("username '{username}' already exists")),
            ),
            Err(e) => Err(AppError::Database(e)),
        }
    }

    async fn find_user_by_username(&self, username: &str) -> Result<Option<User>> {
        let row = sqlx::query(
            "SELECT id, username, password_hash, created_at FROM users WHERE username = $1",
        )
        .bind(username)
        .fetch_optional(&self.pool)
        .await?;

        Ok(row.map(|r| User {
            id: r.get("id"),
            username: r.get("username"),
            password_hash: r.get("password_hash"),
            created_at: r.get("created_at"),
        }))
    }

    async fn find_user_by_id(&self, id: Uuid) -> Result<Option<User>> {
        let row =
            sqlx::query("SELECT id, username, password_hash, created_at FROM users WHERE id = $1")
                .bind(id)
                .fetch_optional(&self.pool)
                .await?;

        Ok(row.map(|r| User {
            id: r.get("id"),
            username: r.get("username"),
            password_hash: r.get("password_hash"),
            created_at: r.get("created_at"),
        }))
    }

    async fn create_room(&self, name: &str, description: &str, created_by: Uuid) -> Result<Room> {
        let id = Uuid::new_v4();
        let created_at = Utc::now();
        let res = sqlx::query(
            "INSERT INTO rooms (id, name, description, created_by, created_at) VALUES ($1, $2, $3, $4, $5)",
        )
        .bind(id)
        .bind(name)
        .bind(description)
        .bind(created_by)
        .bind(created_at)
        .execute(&self.pool)
        .await;

        match res {
            Ok(_) => Ok(Room {
                id,
                name: name.to_string(),
                description: description.to_string(),
                created_by,
                created_at,
            }),
            Err(sqlx::Error::Database(db_err)) if db_err.is_unique_violation() => {
                Err(AppError::Conflict(format!("room '{name}' already exists")))
            }
            Err(e) => Err(AppError::Database(e)),
        }
    }

    async fn list_rooms(&self) -> Result<Vec<Room>> {
        let rows = sqlx::query(
            "SELECT id, name, description, created_by, created_at FROM rooms ORDER BY created_at ASC",
        )
        .fetch_all(&self.pool)
        .await?;

        Ok(rows
            .into_iter()
            .map(|r| Room {
                id: r.get("id"),
                name: r.get("name"),
                description: r.get("description"),
                created_by: r.get("created_by"),
                created_at: r.get("created_at"),
            })
            .collect())
    }

    async fn find_room_by_id(&self, id: Uuid) -> Result<Option<Room>> {
        let row = sqlx::query(
            "SELECT id, name, description, created_by, created_at FROM rooms WHERE id = $1",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;

        Ok(row.map(|r| Room {
            id: r.get("id"),
            name: r.get("name"),
            description: r.get("description"),
            created_by: r.get("created_by"),
            created_at: r.get("created_at"),
        }))
    }

    async fn save_message(
        &self,
        room_id: Uuid,
        sender_id: Uuid,
        sender_username: &str,
        content: &str,
    ) -> Result<ChatMessage> {
        let id = Uuid::new_v4();
        let created_at = Utc::now();
        sqlx::query(
            "INSERT INTO messages (id, room_id, sender_id, sender_username, content, created_at) VALUES ($1, $2, $3, $4, $5, $6)",
        )
        .bind(id)
        .bind(room_id)
        .bind(sender_id)
        .bind(sender_username)
        .bind(content)
        .bind(created_at)
        .execute(&self.pool)
        .await?;

        Ok(ChatMessage {
            id,
            room_id,
            sender_id,
            sender_username: sender_username.to_string(),
            content: content.to_string(),
            created_at,
        })
    }

    async fn list_messages(&self, room_id: Uuid, limit: i64) -> Result<Vec<ChatMessage>> {
        let capped = limit.clamp(1, 200);
        let rows = sqlx::query(
            "SELECT id, room_id, sender_id, sender_username, content, created_at FROM messages WHERE room_id = $1 ORDER BY created_at DESC LIMIT $2",
        )
        .bind(room_id)
        .bind(capped)
        .fetch_all(&self.pool)
        .await?;

        let mut msgs: Vec<ChatMessage> = rows
            .into_iter()
            .map(|r| ChatMessage {
                id: r.get("id"),
                room_id: r.get("room_id"),
                sender_id: r.get("sender_id"),
                sender_username: r.get("sender_username"),
                content: r.get("content"),
                created_at: r.get("created_at"),
            })
            .collect();
        msgs.reverse();
        Ok(msgs)
    }
}

/// Thread-safe in-memory repository for zero-DB local development and fast integration tests.
#[derive(Default)]
pub struct InMemoryRepository {
    users: RwLock<HashMap<Uuid, User>>,
    rooms: RwLock<HashMap<Uuid, Room>>,
    messages: RwLock<HashMap<Uuid, Vec<ChatMessage>>>,
}

impl InMemoryRepository {
    pub fn new() -> Self {
        Self::default()
    }
}

#[async_trait]
impl ChatRepository for InMemoryRepository {
    async fn create_user(&self, username: &str, password_hash: &str) -> Result<User> {
        let mut users = self.users.write().expect("lock poisoned");
        if users.values().any(|u| u.username == username) {
            return Err(AppError::Conflict(format!(
                "username '{username}' already exists"
            )));
        }
        let user = User {
            id: Uuid::new_v4(),
            username: username.to_string(),
            password_hash: password_hash.to_string(),
            created_at: Utc::now(),
        };
        users.insert(user.id, user.clone());
        Ok(user)
    }

    async fn find_user_by_username(&self, username: &str) -> Result<Option<User>> {
        let users = self.users.read().expect("lock poisoned");
        Ok(users.values().find(|u| u.username == username).cloned())
    }

    async fn find_user_by_id(&self, id: Uuid) -> Result<Option<User>> {
        let users = self.users.read().expect("lock poisoned");
        Ok(users.get(&id).cloned())
    }

    async fn create_room(&self, name: &str, description: &str, created_by: Uuid) -> Result<Room> {
        let mut rooms = self.rooms.write().expect("lock poisoned");
        if rooms.values().any(|r| r.name == name) {
            return Err(AppError::Conflict(format!("room '{name}' already exists")));
        }
        let room = Room {
            id: Uuid::new_v4(),
            name: name.to_string(),
            description: description.to_string(),
            created_by,
            created_at: Utc::now(),
        };
        rooms.insert(room.id, room.clone());
        Ok(room)
    }

    async fn list_rooms(&self) -> Result<Vec<Room>> {
        let rooms = self.rooms.read().expect("lock poisoned");
        let mut list: Vec<Room> = rooms.values().cloned().collect();
        list.sort_by_key(|r| r.created_at);
        Ok(list)
    }

    async fn find_room_by_id(&self, id: Uuid) -> Result<Option<Room>> {
        let rooms = self.rooms.read().expect("lock poisoned");
        Ok(rooms.get(&id).cloned())
    }

    async fn save_message(
        &self,
        room_id: Uuid,
        sender_id: Uuid,
        sender_username: &str,
        content: &str,
    ) -> Result<ChatMessage> {
        let msg = ChatMessage {
            id: Uuid::new_v4(),
            room_id,
            sender_id,
            sender_username: sender_username.to_string(),
            content: content.to_string(),
            created_at: Utc::now(),
        };
        let mut msgs = self.messages.write().expect("lock poisoned");
        msgs.entry(room_id).or_default().push(msg.clone());
        Ok(msg)
    }

    async fn list_messages(&self, room_id: Uuid, limit: i64) -> Result<Vec<ChatMessage>> {
        let capped = limit.clamp(1, 200) as usize;
        let msgs = self.messages.read().expect("lock poisoned");
        let list = msgs.get(&room_id).cloned().unwrap_or_default();
        let start = list.len().saturating_sub(capped);
        Ok(list[start..].to_vec())
    }
}
