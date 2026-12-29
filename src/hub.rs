use crate::models::ServerEvent;
use dashmap::DashMap;
use serde::Serialize;
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::RwLock;
use tokio::sync::broadcast;
use uuid::Uuid;

struct RoomChannel {
    tx: broadcast::Sender<ServerEvent>,
    members: RwLock<BTreeSet<String>>,
}

/// Snapshot of real-time hub metrics.
#[derive(Debug, Serialize)]
pub struct HubMetrics {
    pub active_rooms: usize,
    pub connected_clients: usize,
    pub total_messages_broadcast: u64,
}

/// Concurrent room pub/sub hub backed by DashMap and Tokio broadcast channels.
pub struct ChatHub {
    rooms: DashMap<Uuid, RoomChannel>,
    connected_clients: AtomicUsize,
    total_messages: AtomicU64,
}

impl Default for ChatHub {
    fn default() -> Self {
        Self::new()
    }
}

impl ChatHub {
    pub fn new() -> Self {
        Self {
            rooms: DashMap::new(),
            connected_clients: AtomicUsize::new(0),
            total_messages: AtomicU64::new(0),
        }
    }

    pub fn client_connected(&self) {
        self.connected_clients.fetch_add(1, Ordering::Relaxed);
    }

    pub fn client_disconnected(&self) {
        self.connected_clients.fetch_sub(1, Ordering::Relaxed);
    }

    /// Join a room, returning a broadcast receiver and the updated online roster.
    pub fn join_room(
        &self,
        room_id: Uuid,
        username: &str,
    ) -> (broadcast::Receiver<ServerEvent>, Vec<String>) {
        let entry = self.rooms.entry(room_id).or_insert_with(|| {
            let (tx, _) = broadcast::channel(256);
            RoomChannel {
                tx,
                members: RwLock::new(BTreeSet::new()),
            }
        });
        let rx = entry.tx.subscribe();
        let online = {
            let mut m = entry.members.write().expect("lock poisoned");
            m.insert(username.to_string());
            m.iter().cloned().collect::<Vec<_>>()
        };
        let _ = entry.tx.send(ServerEvent::UserJoined {
            room_id,
            username: username.to_string(),
            online: online.clone(),
        });
        (rx, online)
    }

    /// Leave a room and broadcast updated presence.
    pub fn leave_room(&self, room_id: Uuid, username: &str) {
        let mut should_remove = false;
        if let Some(entry) = self.rooms.get(&room_id) {
            let online = {
                let mut m = entry.members.write().expect("lock poisoned");
                m.remove(username);
                should_remove = m.is_empty();
                m.iter().cloned().collect::<Vec<_>>()
            };
            let _ = entry.tx.send(ServerEvent::UserLeft {
                room_id,
                username: username.to_string(),
                online,
            });
        }
        if should_remove {
            self.rooms.remove(&room_id);
        }
    }

    /// Broadcast an event to all subscribers currently in room_id.
    pub fn broadcast(&self, room_id: Uuid, event: ServerEvent) {
        if matches!(event, ServerEvent::Message { .. }) {
            self.total_messages.fetch_add(1, Ordering::Relaxed);
        }
        if let Some(entry) = self.rooms.get(&room_id) {
            let _ = entry.tx.send(event);
        }
    }

    pub fn metrics(&self) -> HubMetrics {
        HubMetrics {
            active_rooms: self.rooms.len(),
            connected_clients: self.connected_clients.load(Ordering::Relaxed),
            total_messages_broadcast: self.total_messages.load(Ordering::Relaxed),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn join_broadcast_and_leave_updates_presence() {
        let hub = ChatHub::new();
        let room_id = Uuid::new_v4();

        let (mut rx1, online1) = hub.join_room(room_id, "alice");
        assert_eq!(online1, vec!["alice"]);
        let _ = rx1.recv().await.unwrap();

        let (mut rx2, online2) = hub.join_room(room_id, "bob");
        assert_eq!(online2, vec!["alice", "bob"]);

        let ev = rx1.recv().await.unwrap();
        assert!(matches!(ev, ServerEvent::UserJoined { username, .. } if username == "bob"));

        hub.leave_room(room_id, "alice");
        let _ = rx2.recv().await.unwrap(); // bob's own join
        let left = rx2.recv().await.unwrap();
        assert!(matches!(left, ServerEvent::UserLeft { username, .. } if username == "alice"));
    }
}
