use std::net::IpAddr;
use std::sync::Arc;

use axum::{
    body::Body,
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        Path, Query, State,
    },
    http::{header, HeaderMap, StatusCode, Uri},
    response::{IntoResponse, Response},
    routing::{delete, get, post, put},
    Json, Router,
};
use chrono::{Datelike, Local, Timelike, Utc};
use futures_util::{SinkExt, StreamExt};
use rust_embed::Embed;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tao::event_loop::EventLoopProxy;
use tower_http::cors::{Any, CorsLayer};
use url::Url;
use uuid::Uuid;


use crate::db::LocalDb;
use crate::error::{AppError, AppResult};
use crate::models::{
    AppSettingsPublic, BackupBundle, Collection, CollectionItem, LibraryEntry, LocalProfile,
    TierList, TierRow, UpdateSettingsRequest, WatchHistoryEntry,
};
use crate::providers::aniliberty::CatalogFilter;
use crate::providers::ProviderHub;
use crate::recommendations::build_recommendations;
use crate::watch_party::{PartyClientEvent, PartyServerEvent, RoomMedia, WatchPartyHub};
use crate::UserEvent;

#[derive(Embed)]
#[folder = "frontend/dist"]
struct FrontendAssets;

#[derive(Clone)]
pub struct AppState {
    pub db: LocalDb,
    pub providers: ProviderHub,
    pub party: WatchPartyHub,
    pub api_port: u16,
    pub lan_enabled: bool,
    pub window_tx: Option<EventLoopProxy<UserEvent>>,
}

pub fn build_router(state: Arc<AppState>) -> Router {
    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods(Any)
        .allow_headers(Any);

    Router::new()
        // Health, Meta & Media Proxies (HLS, Range-aware MP4 stream, Image)
        .route("/api/health", get(health))
        .route("/api/genres", get(get_genres))
        .route("/api/image", get(proxy_image))
        .route("/api/hls", get(proxy_hls))
        .route("/api/stream", get(proxy_stream))
        .route("/api/downloads", get(crate::downloads::list).post(crate::downloads::start))
        .route("/api/downloads/folder", post(crate::downloads::pick_folder))
        .route("/api/downloads/{id}/stop", post(crate::downloads::stop))
        .route("/api/downloads/{id}/open", post(crate::downloads::open_file))
        // Native Window Controls (Pop-Out separate window, OS Fullscreen, Always-on-Top pin)
        .route("/api/window/popout", post(open_popout_window))
        .route("/api/window/fullscreen", post(toggle_fullscreen_window))
        .route("/api/window/pin", post(set_popout_pin))
        // Local Profile (No accounts!)
        .route("/api/profile", get(get_profile).put(update_profile).layer(axum::extract::DefaultBodyLimit::max(36*1024*1024)))
        // Kodik endpoints
        .route("/api/kodik/list", get(get_kodik_popular))
        .route("/api/kodik/refresh", post(refresh_kodik_token))
        // Catalog, Search, Schedule, Resolve, Random, Recommendations
        .route("/api/list", get(list_catalog))
        .route("/api/search", get(search_anime))
        .route("/api/schedule", get(get_schedule))
        .route("/api/schedule/aniliberty", get(get_schedule_aniliberty))
        .route("/api/resolve", get(resolve_anime))
        .route("/api/random", get(get_random_anime))
        .route("/api/recommendations", get(get_recommendations))
        // Anime details, async AniList extra (banner + characters), & translations/players
        .route("/api/anime/{id}", get(get_anime_details))
        .route("/api/anime/{id}/extra", get(get_anime_extra))
        .route("/api/anime/{id}/translations", get(get_anime_translations))
        // Library
        .route("/api/library", get(list_library))
        .route("/api/library/{id}", put(upsert_library).delete(delete_library))
        // Watch History
        .route("/api/history", get(list_history).post(record_history))
        .route("/api/history/{id}", delete(delete_history))
        // Collections
        .route("/api/collections", get(list_collections).post(create_collection))
        .route(
            "/api/collections/{id}",
            put(update_collection).delete(delete_collection),
        )
        // Tier Lists
        .route("/api/tierlists", get(list_tierlists).post(create_tierlist))
        .route(
            "/api/tierlists/{id}",
            put(update_tierlist).delete(delete_tierlist),
        )
        // Achievements & Stats
        .route("/api/episode-scores",get(read_scores).put(save_score))
        .route("/api/music",post(recognize_music))
        .route("/api/goals",get(goal_data).post(save_goals))
        .route("/api/achievements", get(get_achievements).post(hunter_segment))
        // Settings, Backup & Cache
        .route("/api/settings", get(get_settings).put(update_settings))
        .route("/api/snapshot",get(snapshot).post(restore_snapshot).layer(axum::extract::DefaultBodyLimit::max(64*1024*1024)))
        .route("/api/backup", get(export_backup))
        .route("/api/backup/import", post(import_backup).layer(axum::extract::DefaultBodyLimit::max(64*1024*1024)))
        .route("/api/cache/clear", post(clear_cache))
        // Watch Party (REST + WebSocket, no accounts)
        .route(
            "/api/watch-party/rooms",
            get(list_party_rooms).post(create_party_room),
        )
        .route("/api/watch-party/rooms/{room_id}", get(get_party_room))
        .route("/api/watch-party/{room_id}", get(ws_watch_party))
        // Embedded Frontend SPA
        .fallback(serve_frontend)
        .layer(cors)
        .with_state(state)
}

async fn health(State(state): State<Arc<AppState>>) -> AppResult<Json<Value>> {
    let kodik_status = state.providers.cached_kodik_status().await;
    Ok(Json(json!({
        "status": "ok",
        "app": "AniRust",
        "version": env!("CARGO_PKG_VERSION"),
        "accounts_enabled": true,
        "api_port": state.api_port,
        "lan_enabled": state.lan_enabled,
        "native_window": state.window_tx.is_some(),
        "db_path": state.db.path.to_string_lossy(),
        "providers": {
            "aniliberty": "ready",
            "animevost": "ready",
            "cvh": "ready",
            "aksor": "ready",
            "anilist": "ready",
            "kodik": kodik_status
        }
    })))
}

async fn get_genres(State(state): State<Arc<AppState>>) -> AppResult<Json<Value>> {
    let genres = state.providers.genres().await?;
    Ok(Json(json!({ "genres": genres })))
}

// --- Local Profile ---

async fn get_profile(State(state): State<Arc<AppState>>) -> AppResult<Json<LocalProfile>> {
    Ok(Json(state.db.get_profile()?))
}

async fn update_profile(
    State(state): State<Arc<AppState>>,
    Json(mut profile): Json<LocalProfile>,
) -> AppResult<Json<LocalProfile>> {
    if profile.nickname.trim().is_empty() {
        profile.nickname = "Отаку".to_string();
    } else {
        profile.nickname = profile.nickname.trim().chars().take(32).collect();
    }
    profile.bio = profile.bio.chars().take(280).collect();
    profile.favorite_quote = profile.favorite_quote.chars().take(160).collect();
    state.db.save_profile(&profile)?;

    // Also sync Watch Party default nickname smoothly
    if let Ok(mut s) = state.db.get_settings() {
        s.default_nickname = profile.nickname.clone();
        let _ = state.db.save_settings(&s);
    }

    Ok(Json(profile))
}

// --- Kodik helper endpoints ---

#[derive(Debug, Deserialize)]
struct KodikListQuery {
    limit: Option<u32>,
}

async fn get_kodik_popular(
    State(state): State<Arc<AppState>>,
    Query(q): Query<KodikListQuery>,
) -> AppResult<Json<Value>> {
    let items = state
        .providers
        .kodik_popular(q.limit.unwrap_or(24))
        .await?;
    Ok(Json(json!({ "total": items.len(), "items": items })))
}

async fn refresh_kodik_token(State(state): State<Arc<AppState>>) -> AppResult<Json<Value>> {
    let tok = state.providers.refresh_auto_kodik_token().await;
    Ok(Json(json!({
        "ok": tok.is_some(),
        "status": if tok.is_some() { "active (auto)" } else { "offline" }
    })))
}

// --- Catalog, Search, Schedule, Recommendations ---

#[derive(Debug, Deserialize)]
struct ListQuery {
    page: Option<u32>,
    limit: Option<u32>,
    genre: Option<i64>,
    kind: Option<String>,
    status: Option<String>,
    year: Option<i32>,
    season: Option<String>,
    age_rating: Option<String>,
    sorting: Option<String>,
}

async fn list_catalog(
    State(state): State<Arc<AppState>>,
    Query(q): Query<ListQuery>,
) -> AppResult<Json<Value>> {
    let filter = CatalogFilter {
        page: q.page.unwrap_or(1),
        limit: q.limit.unwrap_or(24),
        genre_id: q.genre,
        kind: q.kind,
        status: q.status,
        year: q.year,
        season: q.season,
        age_rating: q.age_rating,
        sorting: q.sorting,
    };
    let page = state.providers.catalog(&filter).await?;
    Ok(Json(serde_json::to_value(page)?))
}

#[derive(Debug, Deserialize)]
struct SearchQuery {
    q: Option<String>,
}

async fn search_anime(
    State(state): State<Arc<AppState>>,
    Query(query): Query<SearchQuery>,
) -> AppResult<Json<Value>> {
    let q = query.q.unwrap_or_default();
    let items = state.providers.search(&q).await?;
    Ok(Json(json!({
        "query": q,
        "total": items.len(),
        "items": items
    })))
}

async fn get_schedule(State(state): State<Arc<AppState>>) -> AppResult<Json<Value>> {
    let days = state.providers.schedule_season().await?;
    Ok(Json(json!({ "source": "anilist", "days": days })))
}

async fn get_schedule_aniliberty(State(state): State<Arc<AppState>>) -> AppResult<Json<Value>> {
    let days = state.providers.schedule_aniliberty().await?;
    Ok(Json(json!({ "source": "aniliberty", "days": days })))
}

#[derive(Debug, Deserialize)]
struct ResolveQuery {
    mal_id: Option<i64>,
    title: Option<String>,
}

async fn resolve_anime(
    State(state): State<Arc<AppState>>,
    Query(q): Query<ResolveQuery>,
) -> AppResult<Json<Value>> {
    let title = q.title.unwrap_or_default();
    let resolved = state.providers.resolve_playable_id(q.mal_id, &title).await;
    Ok(Json(json!({ "id": resolved })))
}

async fn get_random_anime(State(state): State<Arc<AppState>>) -> AppResult<Json<Value>> {
    let card = state.providers.random_anime().await?;
    if let Ok(mut stats) = state.db.get_stats() {
        stats.random_picks = stats.random_picks.saturating_add(1);
        let _ = state.db.save_stats(&stats);
    }
    Ok(Json(serde_json::to_value(card)?))
}

async fn get_recommendations(State(state): State<Arc<AppState>>) -> AppResult<Json<Value>> {
    let recs = build_recommendations(&state.db, &state.providers).await?;
    Ok(Json(json!({ "items": recs })))
}

async fn get_anime_details(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    let details = state.providers.anime_details(&id).await?;
    let library_entry = state.db.get_library_entry(&id)?;
    let history_entry = state.db.get_history_entry(&id)?;
    Ok(Json(json!({
        "details": details,
        "library": library_entry,
        "history": history_entry
    })))
}

async fn get_anime_extra(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    let extra = state.providers.anime_extra(&id).await?;
    Ok(Json(serde_json::to_value(extra)?))
}

async fn get_anime_translations(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    let res = state.providers.translations(&id).await?;
    Ok(Json(serde_json::to_value(res)?))
}

// --- Library ---

async fn list_library(State(state): State<Arc<AppState>>) -> AppResult<Json<Value>> {
    let items = state.db.list_library()?;
    Ok(Json(json!({ "items": items })))
}

#[derive(Debug, Deserialize)]
struct UpsertLibraryReq {
    title: String,
    poster: String,
    status: String,
    #[serde(default)]
    is_favorite: bool,
    score: Option<u8>,
    #[serde(default)]
    genres: Vec<String>,
    notes: Option<String>,
}

async fn upsert_library(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(req): Json<UpsertLibraryReq>,
) -> AppResult<Json<LibraryEntry>> {
    let status = match req.status.as_str() {
        "watching" | "planned" | "completed" | "dropped" => req.status,
        _ => "watching".to_string(),
    };
    let entry = LibraryEntry {
        anime_id: id,
        title: req.title,
        poster: req.poster,
        status,
        is_favorite: req.is_favorite,
        score: req.score.map(|s| s.clamp(1, 10)),
        genres: req.genres,
        notes: req.notes,
        updated_at: Utc::now().to_rfc3339(),
    };
    state.db.upsert_library(&entry)?;
    Ok(Json(entry))
}

async fn delete_library(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    state.db.delete_library(&id)?;
    Ok(Json(json!({ "deleted": true, "id": id })))
}

// --- History & Activity Heatmap ---

async fn list_history(State(state): State<Arc<AppState>>) -> AppResult<Json<Value>> {
    let items = state.db.list_history()?;
    Ok(Json(json!({ "items": items })))
}

#[derive(Debug, Deserialize)]
struct RecordHistoryReq {
    anime_id: String,
    title: String,
    poster: String,
    episode_number: f64,
    episode_title: String,
    position_sec: f64,
    duration_sec: f64,
    #[serde(default)]
    translation_id: String,
    #[serde(default)]
    translation_title: String,
    #[serde(default)]
    genres: Vec<String>,
    #[serde(default)]
    marathon_next: bool,
}

async fn record_history(
    State(state): State<Arc<AppState>>,
    Json(req): Json<RecordHistoryReq>,
) -> AppResult<Json<WatchHistoryEntry>> {
    let prev = state.db.get_history_entry(&req.anime_id)?;
    let is_new_episode = prev
        .as_ref()
        .map(|p| (p.episode_number - req.episode_number).abs() > 0.01)
        .unwrap_or(true);

    let watched_count = match &prev {
        Some(p) if is_new_episode => p.watched_count + 1,
        Some(p) => p.watched_count.max(1),
        None => 1,
    };

    let entry = WatchHistoryEntry {
        anime_id: req.anime_id,
        title: req.title,
        poster: req.poster,
        episode_number: req.episode_number,
        episode_title: req.episode_title,
        position_sec: req.position_sec.max(0.0),
        duration_sec: req.duration_sec.max(0.0),
        translation_id: req.translation_id,
        translation_title: req.translation_title,
        genres: req.genres,
        watched_count,
        updated_at: Utc::now().to_rfc3339(),
    };
    state.db.upsert_history(&entry)?;

    let mut stats = state.db.get_stats()?;
    let now_local = Local::now();
    if is_new_episode {
        stats.total_episodes_watched = stats.total_episodes_watched.saturating_add(1);
        let mins = ((req.duration_sec / 60.0).round() as u32).clamp(1, 180);
        stats.total_watch_minutes = stats.total_watch_minutes.saturating_add(mins.min(24));

        // Update Corbel-style activity heatmap (day 0=Mon..6=Sun, slot 0..3) & monthly bars
        let day_idx = now_local.weekday().num_days_from_monday() as usize;
        let slot_idx = ((now_local.hour() / 6) as usize).min(3);
        let month_idx = (now_local.month0() as usize).min(11);
        stats.activity_heatmap[slot_idx][day_idx] =
            stats.activity_heatmap[slot_idx][day_idx].saturating_add(1);
        stats.monthly_episodes[month_idx] = stats.monthly_episodes[month_idx].saturating_add(1);
    }
    if req.marathon_next {
        stats.current_marathon_streak = stats.current_marathon_streak.saturating_add(1);
        if stats.current_marathon_streak > stats.max_marathon_streak {
            stats.max_marathon_streak = stats.current_marathon_streak;
        }
    }
    if now_local.hour() < 5 {
        stats.night_owl_watched = true;
    } else if (5..9).contains(&now_local.hour()) {
        stats.early_bird_watched = true;
    }
    let _ = state.db.save_stats(&stats);

    Ok(Json(entry))
}

async fn delete_history(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    state.db.delete_history(&id)?;
    Ok(Json(json!({ "deleted": true, "id": id })))
}

// --- Collections ---

async fn list_collections(State(state): State<Arc<AppState>>) -> AppResult<Json<Value>> {
    let items = state.db.list_collections()?;
    Ok(Json(json!({ "items": items })))
}

#[derive(Debug, Deserialize)]
struct SaveCollectionReq {
    name: String,
    #[serde(default)]
    description: String,
    #[serde(default = "default_col_color")]
    color: String,
    #[serde(default)]
    items: Vec<CollectionItem>,
}

fn default_col_color() -> String {
    "#18181b".to_string()
}

async fn create_collection(
    State(state): State<Arc<AppState>>,
    Json(req): Json<SaveCollectionReq>,
) -> AppResult<Json<Collection>> {
    if req.name.trim().is_empty() {
        return Err(AppError::BadRequest("Введите название подборки".into()));
    }
    let now = Utc::now().to_rfc3339();
    let col = Collection {
        id: Uuid::new_v4().to_string(),
        name: req.name.trim().to_string(),
        description: req.description.trim().to_string(),
        color: req.color,
        items: req.items,
        created_at: now.clone(),
        updated_at: now,
    };
    state.db.save_collection(&col)?;
    Ok(Json(col))
}

async fn update_collection(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(req): Json<SaveCollectionReq>,
) -> AppResult<Json<Collection>> {
    let existing = state.db.list_collections()?.into_iter().find(|c| c.id == id);
    let now = Utc::now().to_rfc3339();
    let col = Collection {
        id,
        name: req.name.trim().to_string(),
        description: req.description.trim().to_string(),
        color: req.color,
        items: req.items,
        created_at: existing.map(|c| c.created_at).unwrap_or_else(|| now.clone()),
        updated_at: now,
    };
    state.db.save_collection(&col)?;
    Ok(Json(col))
}

async fn delete_collection(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    state.db.delete_collection(&id)?;
    Ok(Json(json!({ "deleted": true, "id": id })))
}

// --- Tier Lists ---

async fn list_tierlists(State(state): State<Arc<AppState>>) -> AppResult<Json<Value>> {
    let items = state.db.list_tierlists()?;
    Ok(Json(json!({ "items": items })))
}

#[derive(Debug, Deserialize)]
struct SaveTierListReq {
    name: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    rows: Vec<TierRow>,
}

fn default_tier_rows() -> Vec<TierRow> {
    vec![
        TierRow { label: "S".into(), color: "#ef4444".into(), items: vec![] },
        TierRow { label: "A".into(), color: "#f97316".into(), items: vec![] },
        TierRow { label: "B".into(), color: "#eab308".into(), items: vec![] },
        TierRow { label: "C".into(), color: "#22c55e".into(), items: vec![] },
        TierRow { label: "D".into(), color: "#3b82f6".into(), items: vec![] },
    ]
}

async fn create_tierlist(
    State(state): State<Arc<AppState>>,
    Json(req): Json<SaveTierListReq>,
) -> AppResult<Json<TierList>> {
    if req.name.trim().is_empty() {
        return Err(AppError::BadRequest("Введите название тир-листа".into()));
    }
    let now = Utc::now().to_rfc3339();
    let tl = TierList {
        id: Uuid::new_v4().to_string(),
        name: req.name.trim().to_string(),
        description: req.description.trim().to_string(),
        rows: if req.rows.is_empty() {
            default_tier_rows()
        } else {
            req.rows
        },
        created_at: now.clone(),
        updated_at: now,
    };
    state.db.save_tierlist(&tl)?;
    Ok(Json(tl))
}

async fn update_tierlist(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(req): Json<SaveTierListReq>,
) -> AppResult<Json<TierList>> {
    let existing = state.db.list_tierlists()?.into_iter().find(|t| t.id == id);
    let now = Utc::now().to_rfc3339();
    let tl = TierList {
        id,
        name: req.name.trim().to_string(),
        description: req.description.trim().to_string(),
        rows: if req.rows.is_empty() {
            default_tier_rows()
        } else {
            req.rows
        },
        created_at: existing.map(|t| t.created_at).unwrap_or_else(|| now.clone()),
        updated_at: now,
    };
    state.db.save_tierlist(&tl)?;
    Ok(Json(tl))
}

async fn delete_tierlist(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    state.db.delete_tierlist(&id)?;
    Ok(Json(json!({ "deleted": true, "id": id })))
}

// --- Achievements ---

async fn get_achievements(State(state): State<Arc<AppState>>,headers:HeaderMap) -> AppResult<Json<Value>> {
    check_snapshot(&headers,state.api_port)?;
    let journal=state.db.hunter()?;
    let items=journal.items();
    Ok(Json(json!({"unlocked_count":items.len(),"total_count":crate::hunter::TOTAL,
      "episodes":journal.count(),"stats":state.db.get_stats()?,"items":items})))
}

async fn hunter_segment(State(state): State<Arc<AppState>>,headers:HeaderMap,Json(s):Json<crate::hunter::Segment>)->AppResult<Json<Value>>{
    check_snapshot(&headers,state.api_port)?;
    if !(1..=148).contains(&s.episode)||!(1_100_000..=1_800_000).contains(&s.duration)
      ||s.start>=s.end||s.end>s.duration||s.end-s.start>30_000 {
        return Err(AppError::BadRequest("Некорректный интервал просмотра".into()));
    }
    Ok(Json(state.db.track_hunter(s)?))
}

// --- Settings, Backup & Cache ---

async fn get_settings(State(state): State<Arc<AppState>>) -> AppResult<Json<AppSettingsPublic>> {
    let s = state.db.get_settings()?;
    Ok(Json(AppSettingsPublic::from(&s)))
}

async fn update_settings(
    State(state): State<Arc<AppState>>,
    Json(req): Json<UpdateSettingsRequest>,
) -> AppResult<Json<AppSettingsPublic>> {
    let mut s = state.db.get_settings()?;

    if req.clear_kodik_token.unwrap_or(false) {
        s.kodik_token.clear();
    } else if let Some(token) = req.kodik_token {
        s.kodik_token = token.trim().to_string();
    }
    if let Some(id)=req.yummy_id {s.yummy_id=id.trim().to_owned();}
    if let Some(auto_tok) = req.kodik_auto_token {
        s.kodik_auto_token = auto_tok;
    }
    if let Some(port) = req.api_port {
        if port >= 1024 {
            s.api_port = port;
        }
    }
    if let Some(lan) = req.api_lan_enabled {
        s.api_lan_enabled = lan;
    }
    if let Some(theme) = req.theme {
        if matches!(
            theme.as_str(),
            "corbel-light"
                | "corbel-dark"
                | "liquid-frost"
                | "midnight-ink"
                | "matcha-studio"
                | "sakura-vellum"
                | "amoled-noir"
                | "sunset-ember"
                | "custom"
        ) {
            s.theme = theme;
        }
    }
    if let Some(q) = req.preferred_quality {
        if matches!(q.as_str(), "4k" | "1080" | "720" | "480") {
            s.preferred_quality = q;
        }
    }
    if let Some(m) = req.marathon_mode {
        s.marathon_mode = m;
    }
    if let Some(sec) = req.marathon_countdown_sec {
        s.marathon_countdown_sec = sec.clamp(3, 50);
    }
    if let Some(skip) = req.auto_skip_opening {
        s.auto_skip_opening = skip;
    }
    if let Some(nick) = req.default_nickname {
        let trimmed = nick.trim();
        if !trimmed.is_empty() {
            s.default_nickname = trimmed.chars().take(24).collect();
        }
    }
    if let Some(liked) = req.liked_genres {
        s.liked_genres = liked;
    }
    if let Some(disliked) = req.disliked_genres {
        s.disliked_genres = disliked;
    }
    if let Some(ct) = req.custom_theme {
        s.custom_theme = ct;
    }
    if let Some(lg) = req.liquid_glass {
        s.liquid_glass = lg;
    }
    if let Some(saved) = req.saved_themes {
        s.saved_themes = saved;
    }

    state.db.save_settings(&s)?;
    Ok(Json(AppSettingsPublic::from(&s)))
}

async fn export_backup(State(state): State<Arc<AppState>>) -> AppResult<Json<BackupBundle>> {
    if let Ok(mut stats) = state.db.get_stats() {
        stats.backups_exported = stats.backups_exported.saturating_add(1);
        let _ = state.db.save_stats(&stats);
    }
    let bundle = state.db.export_backup()?;
    Ok(Json(bundle))
}

async fn import_backup(
    State(state): State<Arc<AppState>>,
    Json(bundle): Json<BackupBundle>,
) -> AppResult<Json<Value>> {
    state.db.import_backup(bundle)?;
    Ok(Json(json!({ "imported": true })))
}

async fn clear_cache(State(state): State<Arc<AppState>>) -> AppResult<Json<Value>> {
    state.providers.clear_mem_cache().await;
    let cleared = state.db.clear_cache()?;
    Ok(Json(json!({ "cleared": cleared })))
}

// --- Watch Party ---

#[derive(Debug, Deserialize)]
struct CreateRoomReq {
    title: Option<String>,
    media: Option<RoomMedia>,
}

async fn list_party_rooms(State(state): State<Arc<AppState>>) -> Json<Value> {
    let rooms = state.party.list_rooms().await;
    Json(json!({ "rooms": rooms }))
}

async fn create_party_room(
    State(state): State<Arc<AppState>>,
    Json(req): Json<CreateRoomReq>,
) -> Json<Value> {
    let room = state.party.create_room(req.title, req.media).await;
    if let Ok(mut stats) = state.db.get_stats() {
        stats.watch_parties_joined = stats.watch_parties_joined.saturating_add(1);
        let _ = state.db.save_stats(&stats);
    }
    Json(json!({ "room": room }))
}

async fn get_party_room(
    State(state): State<Arc<AppState>>,
    Path(room_id): Path<String>,
) -> AppResult<Json<Value>> {
    let room = state
        .party
        .get_room(&room_id)
        .await
        .ok_or_else(|| AppError::NotFound(format!("Комната {room_id} не найдена")))?;
    Ok(Json(json!({ "room": room })))
}

#[derive(Debug, Deserialize)]
struct WsQuery {
    nickname: Option<String>,
}

async fn ws_watch_party(
    ws: WebSocketUpgrade,
    State(state): State<Arc<AppState>>,
    Path(room_id): Path<String>,
    Query(q): Query<WsQuery>,
) -> Response {
    let nick = q
        .nickname
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "Гость".to_string());

    ws.on_upgrade(move |socket| handle_party_socket(socket, state, room_id, nick))
}

async fn handle_party_socket(
    socket: WebSocket,
    state: Arc<AppState>,
    room_id: String,
    initial_nickname: String,
) {
    let participant_id = Uuid::new_v4().to_string();
    let mut nickname = initial_nickname;

    let Some((snapshot, mut rx)) = state
        .party
        .join_room(&room_id, participant_id.clone(), nickname.clone())
        .await
    else {
        return;
    };

    if let Ok(mut stats) = state.db.get_stats() {
        stats.watch_parties_joined = stats.watch_parties_joined.saturating_add(1);
        let _ = state.db.save_stats(&stats);
    }

    let (mut sender, mut receiver) = socket.split();

    if let Ok(text) = serde_json::to_string(&PartyServerEvent::State { snapshot }) {
        let _ = sender.send(Message::Text(text.into())).await;
    }

    let participant_id_for_send = participant_id.clone();
    let mut send_task = tokio::spawn(async move {
        while let Ok(evt) = rx.recv().await {
            if let PartyServerEvent::Playback { ref sender_id, .. } = evt {
                if sender_id == &participant_id_for_send {
                    continue;
                }
            }
            if let Ok(text) = serde_json::to_string(&evt) {
                if sender.send(Message::Text(text.into())).await.is_err() {
                    break;
                }
            }
        }
    });

    let party = state.party.clone();
    let room_for_recv = room_id.clone();
    let pid_for_recv = participant_id.clone();
    let mut recv_task = tokio::spawn(async move {
        while let Some(Ok(msg)) = receiver.next().await {
            if let Message::Text(text) = msg {
                if let Ok(evt) = serde_json::from_str::<PartyClientEvent>(&text) {
                    match evt {
                        PartyClientEvent::Join { nickname: new_nick } => {
                            if !new_nick.trim().is_empty() {
                                nickname = new_nick.trim().chars().take(24).collect();
                            }
                        }
                        PartyClientEvent::Playback {
                            playing,
                            position_sec,
                        } => {
                            party
                                .update_playback(&room_for_recv, &pid_for_recv, &nickname, playing, position_sec)
                                .await;
                        }
                        PartyClientEvent::ChangeMedia { media } => {
                            party.change_media(&room_for_recv, &nickname, media).await;
                        }
                        PartyClientEvent::Chat { text } => {
                            party.send_chat(&room_for_recv, &nickname, text).await;
                        }
                        PartyClientEvent::Ping => {}
                    }
                }
            }
        }
    });

    tokio::select! {
        _ = &mut send_task => recv_task.abort(),
        _ = &mut recv_task => send_task.abort(),
    }

    state.party.leave_room(&room_id, &participant_id).await;
}

// --- Native Window Controls (Pop-out Player, OS Fullscreen, Always-on-Top) ---

#[derive(Debug, Deserialize)]
struct PopoutReq {
    anime_id: String,
    title: String,
    episode: f64,
    translation_id: Option<String>,
    #[serde(default = "default_true")]
    always_on_top: bool,
}

fn default_true() -> bool {
    true
}

async fn open_popout_window(
    State(state): State<Arc<AppState>>,
    Json(req): Json<PopoutReq>,
) -> AppResult<Json<Value>> {
    let mut url = format!(
        "http://127.0.0.1:{}/?popout=1&anime={}&ep={}",
        state.api_port,
        url::form_urlencoded::byte_serialize(req.anime_id.as_bytes()).collect::<String>(),
        req.episode
    );
    if let Some(tr) = req.translation_id.filter(|s| !s.trim().is_empty()) {
        url.push_str("&tr=");
        url.push_str(&url::form_urlencoded::byte_serialize(tr.as_bytes()).collect::<String>());
    }

    if let Ok(mut stats) = state.db.get_stats() {
        stats.popout_opened = stats.popout_opened.saturating_add(1);
        let _ = state.db.save_stats(&stats);
    }

    if let Some(ref tx) = state.window_tx {
        let _ = tx.send_event(UserEvent::OpenPopout {
            url: url.clone(),
            title: req.title,
            always_on_top: req.always_on_top,
        });
        return Ok(Json(json!({ "opened": true, "native": true, "url": url })));
    }

    Ok(Json(json!({ "opened": false, "native": false, "url": url })))
}

#[derive(Debug, Deserialize)]
struct FullscreenReq {
    enabled:bool,
    #[serde(default)]
    popout: bool,
}

async fn toggle_fullscreen_window(
    State(state): State<Arc<AppState>>,
    body: Option<Json<FullscreenReq>>,
) -> AppResult<Json<Value>> {
    let enabled=body.as_ref().is_some_and(|b|b.enabled);
    let target_popout = body.map(|b| b.popout).unwrap_or(false);
    if let Some(ref tx) = state.window_tx {
        let _ = tx.send_event(UserEvent::ToggleFullscreen { target_popout,enabled });
        return Ok(Json(json!({ "ok": true, "native": true })));
    }
    Ok(Json(json!({ "ok": false, "native": false })))
}

#[derive(Debug, Deserialize)]
struct PinReq {
    pinned: bool,
}

async fn set_popout_pin(
    State(state): State<Arc<AppState>>,
    Json(req): Json<PinReq>,
) -> AppResult<Json<Value>> {
    if let Some(ref tx) = state.window_tx {
        let _ = tx.send_event(UserEvent::SetPopoutPin { pinned: req.pinned });
        return Ok(Json(json!({ "ok": true, "pinned": req.pinned })));
    }
    Ok(Json(json!({ "ok": false, "pinned": req.pinned })))
}

// --- Safe Public URL Validator (blocks SSRF to localhost/private IPs while allowing all public CDNs) ---

pub(crate) fn validate_public_url(raw: &str) -> Option<Url> {
    let parsed = Url::parse(raw).ok()?;
    if parsed.scheme() != "https" && parsed.scheme() != "http" {
        return None;
    }
    let host = parsed.host_str()?.to_lowercase();
    if host == "localhost" || host.ends_with(".local") {
        return None;
    }
    if let Ok(ip) = host.parse::<IpAddr>() {
        match ip {
            IpAddr::V4(v4) => {
                if v4.is_loopback() || v4.is_private() || v4.is_link_local() || v4.is_unspecified()
                {
                    return None;
                }
            }
            IpAddr::V6(v6) => {
                if v6.is_loopback() || v6.is_unspecified() {
                    return None;
                }
            }
        }
    }
    Some(parsed)
}

#[derive(Debug, Deserialize)]
struct ProxyUrlQuery {
    url: String,
}

/// Streaming HLS (.m3u8 + .ts) proxy — fixes CORS blocks on AniLiberty / CDN video servers!
async fn proxy_hls(
    State(state): State<Arc<AppState>>,
    Query(q): Query<ProxyUrlQuery>,
) -> Response {
    let Some(target) = validate_public_url(&q.url) else {
        return (StatusCode::BAD_REQUEST, "Invalid stream URL").into_response();
    };

    let resp = match state
        .providers
        .http
        .get(target.clone())
        .header(header::ACCEPT, "*/*")
        .send()
        .await
    {
        Ok(r) => r,
        Err(_) => return StatusCode::BAD_GATEWAY.into_response(),
    };

    if !resp.status().is_success() {
        return (resp.status(), "Upstream stream error").into_response();
    }

    let content_type = resp
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_lowercase();

    let is_playlist = target.path().to_lowercase().ends_with(".m3u8")
        || content_type.contains("mpegurl")
        || content_type.contains("x-mpegurl");

    if is_playlist {
        let Ok(text) = resp.text().await else {
            return StatusCode::BAD_GATEWAY.into_response();
        };

        let mut rewritten = String::with_capacity(text.len() + 1024);
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                rewritten.push('\n');
                continue;
            }
            if trimmed.starts_with('#') {
                // Rewrite URI="..." inside #EXT-X-KEY, #EXT-X-MAP, #EXT-X-MEDIA
                if let Some(idx) = line.find("URI=\"") {
                    let after = &line[idx + 5..];
                    if let Some(end_q) = after.find('"') {
                        let raw_uri = &after[..end_q];
                        if let Ok(abs) = target.join(raw_uri) {
                            let proxied = format!(
                                "/api/hls?url={}",
                                url::form_urlencoded::byte_serialize(abs.as_str().as_bytes())
                                    .collect::<String>()
                            );
                            rewritten.push_str(&line[..idx + 5]);
                            rewritten.push_str(&proxied);
                            rewritten.push_str(&after[end_q..]);
                            rewritten.push('\n');
                            continue;
                        }
                    }
                }
                rewritten.push_str(line);
                rewritten.push('\n');
            } else {
                // Media segment or child playlist URI
                if let Ok(abs) = target.join(trimmed) {
                    let encoded: String =
                        url::form_urlencoded::byte_serialize(abs.as_str().as_bytes()).collect();
                    rewritten.push_str("/api/hls?url=");
                    rewritten.push_str(&encoded);
                    rewritten.push('\n');
                } else {
                    rewritten.push_str(line);
                    rewritten.push('\n');
                }
            }
        }

        return Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "application/vnd.apple.mpegurl; charset=utf-8")
            .header(header::CACHE_CONTROL, "no-cache")
            .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
            .body(Body::from(rewritten))
            .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response());
    }

    // Stream binary video segments (.ts / .m4s / .mp4) directly with zero buffering delay
    let ct = if content_type.is_empty() {
        "video/mp2t".to_string()
    } else {
        content_type
    };
    let stream = resp.bytes_stream();
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, ct)
        .header(header::CACHE_CONTROL, "public, max-age=3600")
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
        .body(Body::from_stream(stream))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

/// Range-aware direct MP4/video streaming proxy (AnimeVost 720p/480p & direct video CDNs).
/// Forwards HTTP `Range` headers so instant timeline seeking works natively in `<video>`!
async fn proxy_stream(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(q): Query<ProxyUrlQuery>,
) -> Response {
    let Some(target) = validate_public_url(&q.url) else {
        return (StatusCode::BAD_REQUEST, "Invalid stream URL").into_response();
    };

    let mut req_builder = state
        .providers
        .http
        .get(target)
        .header(header::ACCEPT, "*/*");

    if let Some(range) = headers.get(header::RANGE) {
        req_builder = req_builder.header(header::RANGE, range);
    }
    if let Some(if_range) = headers.get(header::IF_RANGE) {
        req_builder = req_builder.header(header::IF_RANGE, if_range);
    }

    let resp = match req_builder.send().await {
        Ok(r) => r,
        Err(_) => return StatusCode::BAD_GATEWAY.into_response(),
    };

    let status = resp.status();
    if !status.is_success() && status != StatusCode::PARTIAL_CONTENT {
        return (status, "Upstream video error").into_response();
    }

    let mut builder = Response::builder()
        .status(status)
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
        .header(header::ACCEPT_RANGES, "bytes");

    if let Some(ct) = resp.headers().get(header::CONTENT_TYPE) {
        builder = builder.header(header::CONTENT_TYPE, ct);
    } else {
        builder = builder.header(header::CONTENT_TYPE, "video/mp4");
    }
    if let Some(cl) = resp.headers().get(header::CONTENT_LENGTH) {
        builder = builder.header(header::CONTENT_LENGTH, cl);
    }
    if let Some(cr) = resp.headers().get(header::CONTENT_RANGE) {
        builder = builder.header(header::CONTENT_RANGE, cr);
    }

    let stream = resp.bytes_stream();
    builder
        .body(Body::from_stream(stream))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

/// Safe public image proxy — guarantees character portraits, banners, posters & Canvas PNG export always work!
async fn proxy_image(
    State(state): State<Arc<AppState>>,
    Query(q): Query<ProxyUrlQuery>,
) -> Response {
    let Some(target) = validate_public_url(&q.url) else {
        return (StatusCode::BAD_REQUEST, "Invalid image URL").into_response();
    };

    // AniList CDN requires TLS renegotiation not supported by native-tls/schannel,
    // and natively sends CORS headers — redirect directly for instant browser loading.
    if target
        .host_str()
        .map(|h| h.eq_ignore_ascii_case("anilist.co") || h.to_lowercase().ends_with(".anilist.co"))
        .unwrap_or(false)
    {
        return (
            StatusCode::TEMPORARY_REDIRECT,
            [(header::LOCATION, target.to_string())],
        )
            .into_response();
    }

    match state
        .providers
        .http
        .get(target)
        .header(header::ACCEPT, "image/avif,image/webp,image/apng,image/*,*/*;q=0.8")
        .send()
        .await
    {
        Ok(resp) if resp.status().is_success() => {
            let content_type = resp
                .headers()
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("image/jpeg")
                .to_string();
            match resp.bytes().await {
                Ok(bytes) => (
                    [
                        (header::CONTENT_TYPE, content_type),
                        (header::CACHE_CONTROL, "public, max-age=86400".to_string()),
                        (header::ACCESS_CONTROL_ALLOW_ORIGIN, "*".to_string()),
                    ],
                    bytes,
                )
                    .into_response(),
                Err(_) => StatusCode::BAD_GATEWAY.into_response(),
            }
        }
        _ => StatusCode::BAD_GATEWAY.into_response(),
    }
}

// --- Embedded Frontend SPA Handler ---

#[derive(Serialize)]
struct MissingUi {
    error: &'static str,
}

async fn serve_frontend(uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    let requested = if path.is_empty() { "index.html" } else { path };

    if let Some(asset) = FrontendAssets::get(requested) {
        let mime = mime_guess::from_path(requested).first_or_octet_stream();
        return ([(header::CONTENT_TYPE, mime.as_ref())], asset.data).into_response();
    }

    if let Some(index) = FrontendAssets::get("index.html") {
        return ([(header::CONTENT_TYPE, "text/html; charset=utf-8")], index.data).into_response();
    }

    (
        StatusCode::NOT_FOUND,
        Json(MissingUi {
            error: "Frontend bundle not embedded",
        }),
    )
        .into_response()
}

#[derive(Deserialize)]
struct MusicRequest {audio:String}

async fn recognize_music(Json(req):Json<MusicRequest>)->Result<Json<Value>,StatusCode>{
    use tokio::io::AsyncWriteExt;
    use std::process::Stdio;
    static SLOTS:tokio::sync::Semaphore=tokio::sync::Semaphore::const_new(2);
    let _permit=SLOTS.try_acquire().map_err(|_|StatusCode::TOO_MANY_REQUESTS)?;
    if req.audio.len()>800000 || !req.audio.starts_with("GkXf"){
        return Err(StatusCode::BAD_REQUEST)
    }
    let dir=std::env::current_exe().map_err(|_|StatusCode::INTERNAL_SERVER_ERROR)?
        .parent().ok_or(StatusCode::INTERNAL_SERVER_ERROR)?.join(".tools/shazam");
    #[cfg(target_os = "windows")]
    let mut cmd = {
        let mut c = tokio::process::Command::new(r"D:\python save\python.exe");
        c.creation_flags(0x08000000);
        c
    };
    #[cfg(not(target_os = "windows"))]
    let mut cmd = tokio::process::Command::new("python3");
    let mut worker = cmd
        .args(["-I","-S","-B","-c",include_str!("shazam.py")]).arg(dir)
        .kill_on_drop(true)
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null())
        .spawn().map_err(|_|StatusCode::SERVICE_UNAVAILABLE)?;
    let result=tokio::time::timeout(std::time::Duration::from_secs(25),async move{
        let mut input=worker.stdin.take().ok_or(StatusCode::BAD_GATEWAY)?;
        input.write_all(req.audio.as_bytes()).await.map_err(|_|StatusCode::BAD_GATEWAY)?;
        drop(input);
        worker.wait_with_output().await.map_err(|_|StatusCode::BAD_GATEWAY)
    }).await.map_err(|_|StatusCode::GATEWAY_TIMEOUT)??;
    serde_json::from_slice(&result.stdout).map(Json).map_err(|_|StatusCode::BAD_GATEWAY)
}

async fn read_scores(State(state):State<Arc<AppState>>)->AppResult<Json<Value>>{
    Ok(Json(json!(state.db.scores()?)))
}
#[derive(Deserialize)]
struct EpisodeScore {key:String,units:u8}
async fn save_score(State(state):State<Arc<AppState>>,Json(score):Json<EpisodeScore>)->AppResult<Json<Value>>{
    if score.key.len()>256 || score.units>20 {return Err(AppError::BadRequest("Неверная оценка".into()))}
    state.db.set_score(score.key,score.units)?;
    Ok(Json(json!(true)))
}

pub(crate) fn check_snapshot(headers:&axum::http::HeaderMap, port:u16)->AppResult<()> {
    let host=format!("127.0.0.1:{port}");
    if headers.get("host").and_then(|v|v.to_str().ok())!=Some(host.as_str()) ||
       headers.get("sec-fetch-site").and_then(|v|v.to_str().ok())!=Some("same-origin") {
        return Err(AppError::BadRequest("Только из приложения".into()))
    }
    Ok(())
}
async fn goal_data(State(state):State<Arc<AppState>>,headers:HeaderMap)->AppResult<Json<Value>>{
    check_snapshot(&headers,state.api_port)?;
    let owner=state.db.cloud_owner()?;
    let mut b=state.db.export_backup()?;
    // Only the presence of custom images matters for rewards.
    for image in [&mut b.profile.avatar_url,&mut b.profile.banner_url] {
        if !image.is_empty(){*image="set".into()}
    }
    if owner!=state.db.cloud_owner()?{return Err(AppError::BadRequest("Профиль изменился".into()))}
    Ok(Json(json!({"owner":owner,"goals":b.goals,"profile":b.profile,"history":b.history,
        "stats":b.stats,"library":b.library,"collections":b.collections,"tierlists":b.tierlists,
        "episode_scores":b.episode_scores})))
}
async fn save_goals(State(state):State<Arc<AppState>>,headers:HeaderMap,Json(body):Json<Value>)->AppResult<Json<Value>>{
    check_snapshot(&headers,state.api_port)?;
    state.db.save_goals(body["owner"].as_str().unwrap_or(""),&body["goals"])?;
    Ok(Json(json!(true)))
}
async fn snapshot(State(state):State<Arc<AppState>>, headers:axum::http::HeaderMap)->AppResult<Json<Value>>{
    check_snapshot(&headers,state.api_port)?;
    let mut data=serde_json::to_value(state.db.export_backup()?)?;
    data.as_object_mut().unwrap().remove("settings");
    data.as_object_mut().unwrap().remove("exported_at");
    Ok(Json(json!({"owner":state.db.cloud_owner()?,"data":data})))
}
async fn restore_snapshot(State(state):State<Arc<AppState>>, headers:axum::http::HeaderMap,Json(mut body):Json<Value>)->AppResult<Json<Value>>{
    check_snapshot(&headers,state.api_port)?;
    let owner=body["owner"].as_str().unwrap_or("").to_string();
    if owner!="guest" && uuid::Uuid::parse_str(&owner).is_err(){return Err(AppError::BadRequest("Неверный профиль".into()))}
    let data=if body["data"].is_object(){
        let mut data=body["data"].take();
        data["settings"]=serde_json::to_value(AppSettingsPublic::from(&state.db.get_settings()?))?;
        data["exported_at"]=json!("");
        Some(serde_json::from_value(data)?)
    }else{None};
    state.db.switch_snapshot(&owner,data)?;
    Ok(Json(json!(true)))
}
