use std::collections::HashMap;
use std::sync::Arc;

use chrono::Utc;
use serde::{Deserialize, Serialize};
use tokio::sync::{broadcast, RwLock};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoomMedia {
    pub anime_id: String,
    pub anime_title: String,
    pub poster: String,
    pub episode_number: f64,
    pub episode_title: String,
    pub stream_url: Option<String>,
    pub embed_url: Option<String>,
    pub translation_title: String,
    #[serde(default)]
    pub translation_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessage {
    pub id: String,
    pub sender: String,
    pub text: String,
    pub timestamp: String,
    pub is_system: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoomParticipant {
    pub id: String,
    pub nickname: String,
    pub is_host: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoomSnapshot {
    pub room_id: String,
    pub title: String,
    pub playing: bool,
    pub position_sec: f64,
    pub updated_at_ms: i64,
    pub media: Option<RoomMedia>,
    pub participants: Vec<RoomParticipant>,
    pub chat: Vec<ChatMessage>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PartyServerEvent {
    State { snapshot: RoomSnapshot },
    Playback {
        sender: String,
        #[serde(default)]
        sender_id: String,
        playing: bool,
        position_sec: f64,
        updated_at_ms: i64,
    },
    MediaChanged {
        sender: String,
        media: RoomMedia,
    },
    Chat { message: ChatMessage },
    Participants { participants: Vec<RoomParticipant> },
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PartyClientEvent {
    Join { nickname: String },
    Playback { playing: bool, position_sec: f64 },
    ChangeMedia { media: RoomMedia },
    Chat { text: String },
    Ping,
}

pub struct PartyRoom {
    pub snapshot: RoomSnapshot,
    pub tx: broadcast::Sender<PartyServerEvent>,
}

#[derive(Clone, Default)]
pub struct WatchPartyHub {
    rooms: Arc<RwLock<HashMap<String, PartyRoom>>>,
}

fn generate_room_code() -> String {
    let raw = Uuid::new_v4().simple().to_string().to_uppercase();
    format!("AR-{}", &raw[..6])
}

impl WatchPartyHub {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn create_room(&self, title: Option<String>, media: Option<RoomMedia>) -> RoomSnapshot {
        let room_id = generate_room_code();
        let (tx, _) = broadcast::channel(128);
        let snapshot = RoomSnapshot {
            room_id: room_id.clone(),
            title: title
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| format!("Комната {room_id}")),
            playing: false,
            position_sec: 0.0,
            updated_at_ms: Utc::now().timestamp_millis(),
            media,
            participants: vec![],
            chat: vec![ChatMessage {
                id: Uuid::new_v4().to_string(),
                sender: "Система".into(),
                text: format!("Комната {room_id} создана! Поделитесь кодом с друзьями — аккаунт не нужен."),
                timestamp: Utc::now().to_rfc3339(),
                is_system: true,
            }],
        };

        let mut rooms = self.rooms.write().await;
        rooms.insert(
            room_id,
            PartyRoom {
                snapshot: snapshot.clone(),
                tx,
            },
        );
        snapshot
    }

    fn live_snapshot(snapshot: &RoomSnapshot) -> RoomSnapshot {
        let mut s = snapshot.clone();
        let now_ms = Utc::now().timestamp_millis();
        if s.playing {
            let elapsed = ((now_ms - s.updated_at_ms).max(0) as f64) / 1000.0;
            s.position_sec = (s.position_sec + elapsed).max(0.0);
        }
        s.updated_at_ms = now_ms;
        s
    }

    pub async fn list_rooms(&self) -> Vec<RoomSnapshot> {
        let rooms = self.rooms.read().await;
        rooms.values().map(|r| Self::live_snapshot(&r.snapshot)).collect()
    }

    pub async fn get_room(&self, room_id: &str) -> Option<RoomSnapshot> {
        let rooms = self.rooms.read().await;
        rooms.get(&room_id.to_uppercase()).map(|r| Self::live_snapshot(&r.snapshot))
    }

    pub async fn join_room(
        &self,
        room_id: &str,
        participant_id: String,
        nickname: String,
    ) -> Option<(RoomSnapshot, broadcast::Receiver<PartyServerEvent>)> {
        let key = room_id.to_uppercase();
        let mut rooms = self.rooms.write().await;
        let room = rooms.get_mut(&key)?;

        let clean_nick = nickname.trim();
        let final_nick = if clean_nick.is_empty() {
            "Гость".to_string()
        } else {
            clean_nick.chars().take(24).collect()
        };

        let is_host = room.snapshot.participants.is_empty();
        room.snapshot.participants.push(RoomParticipant {
            id: participant_id,
            nickname: final_nick.clone(),
            is_host,
        });

        let msg = ChatMessage {
            id: Uuid::new_v4().to_string(),
            sender: "Система".into(),
            text: format!("{final_nick} присоединился к просмотру"),
            timestamp: Utc::now().to_rfc3339(),
            is_system: true,
        };
        room.snapshot.chat.push(msg.clone());
        if room.snapshot.chat.len() > 150 {
            room.snapshot.chat.remove(0);
        }

        let rx = room.tx.subscribe();
        let _ = room.tx.send(PartyServerEvent::Participants {
            participants: room.snapshot.participants.clone(),
        });
        let _ = room.tx.send(PartyServerEvent::Chat { message: msg });

        Some((Self::live_snapshot(&room.snapshot), rx))
    }

    pub async fn leave_room(&self, room_id: &str, participant_id: &str) {
        let key = room_id.to_uppercase();
        let mut rooms = self.rooms.write().await;
        if let Some(room) = rooms.get_mut(&key) {
            let removed = room
                .snapshot
                .participants
                .iter()
                .find(|p| p.id == participant_id)
                .cloned();
            room.snapshot
                .participants
                .retain(|p| p.id != participant_id);

            if let Some(p) = removed {
                if p.is_host {
                    if let Some(first) = room.snapshot.participants.first_mut() {
                        first.is_host = true;
                    }
                }
                let msg = ChatMessage {
                    id: Uuid::new_v4().to_string(),
                    sender: "Система".into(),
                    text: format!("{} покинул(а) комнату", p.nickname),
                    timestamp: Utc::now().to_rfc3339(),
                    is_system: true,
                };
                room.snapshot.chat.push(msg.clone());
                let _ = room.tx.send(PartyServerEvent::Participants {
                    participants: room.snapshot.participants.clone(),
                });
                let _ = room.tx.send(PartyServerEvent::Chat { message: msg });
            }
        }
    }

    pub async fn update_playback(
        &self,
        room_id: &str,
        sender_id: &str,
        sender: &str,
        playing: bool,
        position_sec: f64,
    ) {
        let key = room_id.to_uppercase();
        let mut rooms = self.rooms.write().await;
        if let Some(room) = rooms.get_mut(&key) {
            let now_ms = Utc::now().timestamp_millis();
            room.snapshot.playing = playing;
            room.snapshot.position_sec = position_sec.max(0.0);
            room.snapshot.updated_at_ms = now_ms;
            let _ = room.tx.send(PartyServerEvent::Playback {
                sender: sender.to_string(),
                sender_id: sender_id.to_string(),
                playing,
                position_sec: room.snapshot.position_sec,
                updated_at_ms: now_ms,
            });
        }
    }

    pub async fn change_media(&self, room_id: &str, sender: &str, media: RoomMedia) {
        let key = room_id.to_uppercase();
        let mut rooms = self.rooms.write().await;
        if let Some(room) = rooms.get_mut(&key) {
            room.snapshot.media = Some(media.clone());
            room.snapshot.position_sec = 0.0;
            room.snapshot.playing = false;
            room.snapshot.updated_at_ms = Utc::now().timestamp_millis();

            let msg = ChatMessage {
                id: Uuid::new_v4().to_string(),
                sender: "Система".into(),
                text: format!(
                    "{sender} включил(а): {} — серия {}",
                    media.anime_title, media.episode_number
                ),
                timestamp: Utc::now().to_rfc3339(),
                is_system: true,
            };
            room.snapshot.chat.push(msg.clone());

            let _ = room.tx.send(PartyServerEvent::MediaChanged {
                sender: sender.to_string(),
                media,
            });
            let _ = room.tx.send(PartyServerEvent::Chat { message: msg });
        }
    }

    pub async fn send_chat(&self, room_id: &str, sender: &str, text: String) {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return;
        }
        let key = room_id.to_uppercase();
        let mut rooms = self.rooms.write().await;
        if let Some(room) = rooms.get_mut(&key) {
            let msg = ChatMessage {
                id: Uuid::new_v4().to_string(),
                sender: sender.to_string(),
                text: trimmed.chars().take(500).collect(),
                timestamp: Utc::now().to_rfc3339(),
                is_system: false,
            };
            room.snapshot.chat.push(msg.clone());
            if room.snapshot.chat.len() > 150 {
                room.snapshot.chat.remove(0);
            }
            let _ = room.tx.send(PartyServerEvent::Chat { message: msg });
        }
    }
}
