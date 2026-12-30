use std::collections::HashMap;
use std::sync::Arc;

use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        Path, Query, State,
    },
    http::{header, StatusCode, Uri},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use futures_util::{SinkExt, StreamExt};
use rust_embed::Embed;
use serde::Deserialize;
use serde_json::{json, Value};
use tao::event_loop::EventLoopProxy;
use tower_http::cors::{Any, CorsLayer};
use url::Url;

use crate::providers::{CatalogFilter, ProviderHub};
use crate::watch_party::{PartyClientEvent, RoomMedia, WatchPartyHub};
use crate::UserEvent;

#[derive(Embed)]
#[folder = "../ReadRust-Web/dist/client"]
struct FrontendAssets;

#[derive(Clone)]
pub struct AppState {
    pub providers: ProviderHub,
    pub party: WatchPartyHub,
    pub api_port: u16,
    pub window_tx: Option<EventLoopProxy<UserEvent>>,
}

pub fn build_router(state: Arc<AppState>) -> Router {
    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods(Any)
        .allow_headers(Any);

    Router::new()
        .route("/api/health", get(health))
        .route("/api/genres", get(get_genres))
        .route("/api/image", get(proxy_image))
        .route("/api/chapter", get(get_chapter))
        .route("/api/kodik/list", get(get_popular))
        .route("/api/kodik/refresh", post(refresh_providers))
        .route("/api/list", get(list_catalog))
        .route("/api/search", get(search_titles))
        .route("/api/schedule", get(get_schedule))
        .route("/api/schedule/aniliberty", get(get_schedule))
        .route("/api/resolve", get(resolve_title))
        .route("/api/random", get(get_random))
        .route("/api/anime/{id}", get(get_details))
        .route("/api/anime/{id}/extra", get(get_extra))
        .route("/api/anime/{id}/translations", get(get_translations))
        .route("/api/cache/clear", post(clear_cache))
        .route("/api/watch-party/rooms", get(list_rooms).post(create_room))
        .route("/api/watch-party/rooms/{room_id}", get(get_room))
        .route("/api/watch-party/{room_id}", get(party_ws))
        .fallback(serve_spa)
        .layer(cors)
        .with_state(state)
}

async fn health(State(st): State<Arc<AppState>>) -> Json<Value> {
    Json(json!({
        "status": "ok",
        "app": "ReadRust Desktop",
        "version": "1.0.0",
        "mode": "desktop",
        "accounts_enabled": true,
        "api_port": st.api_port,
        "lan_enabled": false,
        "native_window": st.window_tx.is_some(),
        "db_path": "WebView2 IndexedDB + Supabase Discord Sync",
        "providers": {
            "mangalib": "ready",
            "ranobelib": "ready",
            "remanga": "ready",
            "mangadex": "ready",
            "shikimori": "ready",
            "anilist": "ready",
            "fantlab": "ready",
            "wikisource": "ready",
            "ilibrary": "ready"
        }
    }))
}

async fn get_genres(State(st): State<Arc<AppState>>) -> Json<Value> {
    Json(json!({ "genres": st.providers.genres() }))
}

#[derive(Deserialize)]
struct ListParams {
    page: Option<u32>,
    limit: Option<usize>,
    genre: Option<u32>,
    kind: Option<String>,
    status: Option<String>,
    year: Option<i32>,
    season: Option<String>,
    sorting: Option<String>,
}

async fn list_catalog(State(st): State<Arc<AppState>>, Query(q): Query<ListParams>) -> Json<Value> {
    let page = st
        .providers
        .catalog(CatalogFilter {
            page: q.page.unwrap_or(1),
            limit: q.limit.unwrap_or(24),
            genre_id: q.genre,
            kind: q.kind,
            status: q.status,
            year: q.year,
            season: q.season,
            sorting: q.sorting,
        })
        .await;
    Json(page)
}

async fn get_popular(
    State(st): State<Arc<AppState>>,
    Query(q): Query<HashMap<String, String>>,
) -> Json<Value> {
    let limit = q.get("limit").and_then(|v| v.parse().ok()).unwrap_or(24usize);
    let items: Vec<Value> = st.providers.get_mixed_home_pool().await.into_iter().take(limit).collect();
    Json(json!({ "total": items.len(), "items": items }))
}

async fn refresh_providers(State(st): State<Arc<AppState>>) -> Json<Value> {
    st.providers.clear_cache();
    Json(json!({ "ok": true, "status": "active" }))
}

async fn search_titles(
    State(st): State<Arc<AppState>>,
    Query(q): Query<HashMap<String, String>>,
) -> Json<Value> {
    let query = q.get("q").cloned().unwrap_or_default();
    let items = st.providers.search(&query).await;
    Json(json!({ "query": query, "total": items.len(), "items": items }))
}

async fn get_schedule(State(st): State<Arc<AppState>>) -> Json<Value> {
    let days = st.providers.schedule_season().await;
    Json(json!({ "source": "readrust_chapters", "days": days }))
}

async fn resolve_title(
    State(st): State<Arc<AppState>>,
    Query(q): Query<HashMap<String, String>>,
) -> Json<Value> {
    let title = q.get("title").cloned().unwrap_or_default();
    let found = st.providers.search(&title).await;
    let id = found.first().and_then(|x| x["id"].as_str()).map(String::from);
    Json(json!({ "id": id }))
}

async fn get_random(State(st): State<Arc<AppState>>) -> Json<Value> {
    let pool = st.providers.get_mixed_home_pool().await;
    let idx = (chrono::Utc::now().timestamp_subsec_nanos() as usize) % pool.len().max(1);
    Json(pool.get(idx).cloned().unwrap_or(json!({})))
}

async fn get_details(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> Response {
    match st.providers.anime_details(&id).await {
        Some(details) => Json(json!({ "details": details })).into_response(),
        None => (StatusCode::NOT_FOUND, Json(json!({ "error": true, "message": "Произведение не найдено" }))).into_response(),
    }
}

async fn get_extra(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> Json<Value> {
    Json(st.providers.anime_extra(&id).await)
}

async fn get_translations(State(st): State<Arc<AppState>>, Path(id): Path<String>) -> Json<Value> {
    Json(st.providers.translations(&id).await)
}

#[derive(Deserialize)]
struct ChapterParams {
    source: String,
    id: Option<String>,
    slug: Option<String>,
    vol: Option<String>,
    num: Option<String>,
    branch: Option<String>,
}

async fn get_chapter(State(st): State<Arc<AppState>>, Query(q): Query<ChapterParams>) -> Response {
    match st
        .providers
        .chapter_content(
            &q.source,
            q.id.as_deref(),
            q.slug.as_deref(),
            q.vol.as_deref(),
            q.num.as_deref(),
            q.branch.as_deref(),
        )
        .await
    {
        Some(ch) => Json(ch).into_response(),
        None => (StatusCode::NOT_FOUND, Json(json!({ "error": true, "message": "Не удалось загрузить главу" }))).into_response(),
    }
}

async fn clear_cache(State(st): State<Arc<AppState>>) -> Json<Value> {
    let cleared = st.providers.clear_cache();
    Json(json!({ "cleared": cleared }))
}

fn infer_referer(host: &str) -> Option<&'static str> {
    if host.contains("reimg") || host.contains("remanga") {
        Some("https://remanga.org/")
    } else if host.contains("ranobelib") {
        Some("https://ranobelib.me/")
    } else if host.contains("imglib") || host.contains("imgslib") || host.contains("cdnlib") || host.contains("cdnrulib") || host.contains("mixlib") || host.contains("mangalib") {
        Some("https://mangalib.me/")
    } else if host.contains("rulate") {
        Some("https://tl.rulate.ru/")
    } else if host.contains("mangadex") {
        Some("https://mangadex.org/")
    } else if host.contains("shikimori") {
        Some("https://shikimori.one/")
    } else if host.contains("fantlab") {
        Some("https://fantlab.ru/")
    } else {
        None
    }
}

async fn proxy_image(
    State(st): State<Arc<AppState>>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let Some(raw) = q.get("url") else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let Ok(parsed) = Url::parse(raw) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    if parsed.scheme() != "https" && parsed.scheme() != "http" {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let host = parsed.host_str().unwrap_or("").to_lowercase();
    if host == "localhost" || host == "127.0.0.1" {
        return StatusCode::BAD_REQUEST.into_response();
    }

    let mut req = st.providers.http.get(parsed.as_str()).header("Accept", "image/avif,image/webp,image/*,*/*;q=0.8");
    if let Some(r) = infer_referer(&host) {
        req = req.header("Referer", r);
    }
    let Ok(resp) = req.send().await else {
        return StatusCode::BAD_GATEWAY.into_response();
    };
    if !resp.status().is_success() {
        return StatusCode::BAD_GATEWAY.into_response();
    }
    let ct = resp
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("image/jpeg")
        .to_string();
    let Ok(bytes) = resp.bytes().await else {
        return StatusCode::BAD_GATEWAY.into_response();
    };
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, ct),
            (header::CACHE_CONTROL, "public, max-age=86400".to_string()),
            (header::ACCESS_CONTROL_ALLOW_ORIGIN, "*".to_string()),
        ],
        bytes,
    )
        .into_response()
}

// --- Read Party WebSocket ---

async fn list_rooms(State(st): State<Arc<AppState>>) -> Json<Value> {
    Json(json!({ "rooms": st.party.list_rooms().await }))
}

#[derive(Deserialize)]
struct CreateRoomBody {
    title: Option<String>,
    media: Option<RoomMedia>,
}

async fn create_room(State(st): State<Arc<AppState>>, Json(body): Json<CreateRoomBody>) -> Json<Value> {
    let room = st.party.create_room(body.title, body.media).await;
    Json(json!({ "room": room }))
}

async fn get_room(State(st): State<Arc<AppState>>, Path(room_id): Path<String>) -> Response {
    match st.party.get_room(&room_id).await {
        Some(r) => Json(json!({ "room": r })).into_response(),
        None => (StatusCode::NOT_FOUND, Json(json!({ "error": true, "message": "Комната не найдена" }))).into_response(),
    }
}

async fn party_ws(
    State(st): State<Arc<AppState>>,
    Path(room_id): Path<String>,
    Query(q): Query<HashMap<String, String>>,
    ws: WebSocketUpgrade,
) -> impl IntoResponse {
    let nick = q.get("nickname").cloned().unwrap_or_else(|| "Читатель".to_string());
    ws.on_upgrade(move |socket| handle_ws(socket, st, room_id, nick))
}

async fn handle_ws(socket: WebSocket, st: Arc<AppState>, room_id: String, nick: String) {
    let peer_id = uuid::Uuid::new_v4().to_string();
    let Some((snapshot, mut rx)) = st.party.join_room(&room_id, peer_id.clone(), nick.clone()).await else {
        return;
    };
    let (mut sender, mut receiver) = socket.split();
    if let Ok(txt) = serde_json::to_string(&json!({"type": "state", "snapshot": snapshot})) {
        let _ = sender.send(Message::Text(txt.into())).await;
    }

    let send_task = tokio::spawn(async move {
        while let Ok(evt) = rx.recv().await {
            if let Ok(txt) = serde_json::to_string(&evt) {
                if sender.send(Message::Text(txt.into())).await.is_err() {
                    break;
                }
            }
        }
    });

    while let Some(Ok(Message::Text(txt))) = receiver.next().await {
        if let Ok(evt) = serde_json::from_str::<PartyClientEvent>(&txt) {
            match evt {
                PartyClientEvent::Playback { playing, position_sec } => {
                    st.party.update_playback(&room_id, &nick, playing, position_sec).await;
                }
                PartyClientEvent::ChangeMedia { media } => {
                    st.party.change_media(&room_id, &nick, media).await;
                }
                PartyClientEvent::Chat { text } => {
                    st.party.send_chat(&room_id, &nick, text).await;
                }
                _ => {}
            }
        }
    }

    send_task.abort();
    st.party.leave_room(&room_id, &peer_id).await;
}

// --- Embedded React SPA ---

async fn serve_spa(uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    let file = if path.is_empty() {
        FrontendAssets::get("index.html")
    } else {
        FrontendAssets::get(path).or_else(|| FrontendAssets::get("index.html"))
    };
    match file {
        Some(content) => {
            let mime = mime_guess::from_path(if path.is_empty() || FrontendAssets::get(path).is_none() {
                "index.html"
            } else {
                path
            })
            .first_or_octet_stream();
            (
                StatusCode::OK,
                [(header::CONTENT_TYPE, mime.as_ref().to_string())],
                content.data.into_owned(),
            )
                .into_response()
        }
        None => (StatusCode::NOT_FOUND, "Not Found").into_response(),
    }
}
