pub mod aniliberty;
pub mod anilist;
pub mod animevost;
pub mod kodik;
pub mod yummy;

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use tokio::sync::RwLock;

use crate::db::LocalDb;
use crate::error::{AppError, AppResult};
use crate::models::{
    AnimeCard, AnimeDetails, AnimeExtra, CatalogPage, GenreInfo, ScheduleDay, TranslationOption,
    TranslationsResponse,
};

use self::aniliberty::{AniLibertyClient, CatalogFilter};
use self::anilist::AniListClient;
use self::animevost::AnimeVostClient;
use self::kodik::KodikClient;
use self::yummy::YummyClient;

fn build_smart_http_client() -> reqwest::Result<reqwest::Client> {
    #[cfg(target_os = "macos")]
    {
        reqwest::Client::builder()
            .user_agent("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36")
            .no_proxy()
            .connect_timeout(Duration::from_secs(3))
            .timeout(Duration::from_secs(7))
            .pool_max_idle_per_host(3)
            .pool_idle_timeout(Duration::from_secs(15))
            .build()
    }
    #[cfg(not(target_os = "macos"))]
    {
        reqwest::Client::builder()
            .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36")
            .no_proxy()
            .connect_timeout(Duration::from_secs(3))
            .timeout(Duration::from_secs(7))
            .pool_max_idle_per_host(16)
            .build()
    }
}

#[derive(Clone)]
pub struct ProviderHub {
    pub http: reqwest::Client,
    pub aniliberty: AniLibertyClient,
    pub kodik: KodikClient,
    pub animevost: AnimeVostClient,
    pub yummy: YummyClient,
    pub anilist: AniListClient,
    pub db: LocalDb,
    /// Ultra-fast RAM cache in front of redb so switching tabs/episodes is ~0.05ms!
    mem_cache: Arc<RwLock<HashMap<String, (i64, String)>>>,
    kodik_status_cached: Arc<RwLock<String>>,
    aniliberty_down_until: Arc<AtomicI64>,
    anilist_down_until: Arc<AtomicI64>,
}

impl ProviderHub {
    pub fn new(db: LocalDb) -> AppResult<Self> {
        let http = build_smart_http_client()?;

        Ok(Self {
            aniliberty: AniLibertyClient::new(http.clone()),
            kodik: KodikClient::new(http.clone()),
            animevost: AnimeVostClient::new(http.clone()),
            yummy: YummyClient::new(http.clone()),
            anilist: AniListClient::new(http.clone()),
            http,
            db,
            mem_cache: Arc::new(RwLock::new(HashMap::new())),
            kodik_status_cached: Arc::new(RwLock::new("initializing".to_string())),
            aniliberty_down_until: Arc::new(AtomicI64::new(0)),
            anilist_down_until: Arc::new(AtomicI64::new(0)),
        })
    }

    fn is_down(marker: &AtomicI64) -> bool {
        Utc::now().timestamp() < marker.load(Ordering::Relaxed)
    }

    fn mark_down(marker: &AtomicI64, secs: i64) {
        marker.store(Utc::now().timestamp() + secs, Ordering::Relaxed);
    }

    fn mark_up(marker: &AtomicI64) {
        marker.store(0, Ordering::Relaxed);
    }

    async fn cache_get<T: serde::de::DeserializeOwned + serde::Serialize>(&self, key: &str) -> Option<T> {
        let now = Utc::now().timestamp();
        {
            let map = self.mem_cache.read().await;
            if let Some((exp, raw)) = map.get(key) {
                if *exp > now {
                    if let Ok(val) = serde_json::from_str::<T>(raw) {
                        return Some(val);
                    }
                }
            }
        }
        if let Some(val) = self.db.get_cache::<T>(key) {
            if let Ok(raw) = serde_json::to_string(&val) {
                if raw.len() <= 262_144 {
                    let mut map = self.mem_cache.write().await;
                    if map.len() >= 80 {
                        map.retain(|_, (e, _)| *e > now);
                        if map.len() >= 80 {
                            map.clear();
                        }
                        map.shrink_to(96);
                    }
                    map.insert(key.to_string(), (now + 300, raw));
                }
            }
            return Some(val);
        }
        None
    }

    async fn cache_set<T: serde::Serialize>(&self, key: &str, value: &T, ttl_secs: i64) {
        if let Ok(raw) = serde_json::to_string(value) {
            if raw.len() <= 262_144 {
                let exp = Utc::now().timestamp() + ttl_secs;
                let mut map = self.mem_cache.write().await;
                if map.len() >= 80 {
                    let now = Utc::now().timestamp();
                    map.retain(|_, (e, _)| *e > now);
                    if map.len() >= 80 {
                        map.clear();
                    }
                    map.shrink_to(96);
                }
                map.insert(key.to_string(), (exp, raw));
            }
        }
        self.db.set_cache(key, value, ttl_secs);
    }

    pub async fn clear_mem_cache(&self) {
        let mut map = self.mem_cache.write().await;
        map.clear();
        map.shrink_to_fit();
    }

    pub async fn cached_kodik_status(&self) -> String {
        self.kodik_status_cached.read().await.clone()
    }

    pub async fn resolve_kodik_token(&self) -> (Option<String>, &'static str) {
        let settings = self.db.get_settings().unwrap_or_default();
        let custom = settings.kodik_token.trim().to_string();
        if !custom.is_empty() {
            *self.kodik_status_cached.write().await = "active (custom)".to_string();
            return (Some(custom), "custom");
        }
        if !settings.kodik_auto_token {
            *self.kodik_status_cached.write().await = "disabled".to_string();
            return (None, "disabled");
        }

        if let Some(cached) = self.cache_get::<String>("kodik:auto_token").await {
            if !cached.is_empty() {
                *self.kodik_status_cached.write().await = "active (auto)".to_string();
                return (Some(cached), "auto");
            }
        }

        if let Some(fresh) = self.kodik.fetch_working_public_token().await {
            self.cache_set("kodik:auto_token", &fresh, 21600).await;
            *self.kodik_status_cached.write().await = "active (auto)".to_string();
            return (Some(fresh), "auto");
        }

        *self.kodik_status_cached.write().await = "offline".to_string();
        (None, "auto")
    }

    pub async fn refresh_auto_kodik_token(&self) -> Option<String> {
        if let Some(fresh) = self.kodik.fetch_working_public_token().await {
            self.cache_set("kodik:auto_token", &fresh, 21600).await;
            *self.kodik_status_cached.write().await = "active (auto)".to_string();
            Some(fresh)
        } else {
            *self.kodik_status_cached.write().await = "offline".to_string();
            None
        }
    }

    pub async fn catalog(&self, filter: &CatalogFilter) -> AppResult<CatalogPage> {
        if filter.season.is_none() && matches!(filter.sorting.as_deref(),Some("POPULAR_DESC"|"RATING_DESC")){
            static LOCK:tokio::sync::Mutex<()>=tokio::sync::Mutex::const_new(());
            let _guard=LOCK.lock().await;
            let key="rank:shiki:1";
            let all=if let Some(rows)=self.cache_get::<Vec<aniliberty::Ranked>>(key).await {rows}
              else {match self.aniliberty.ranking().await {
                Ok(rows)=>{
                    self.cache_set(key,&rows,86400).await;
                    self.cache_set("ranking:previous",&rows,2592000).await;
                    rows
                }
                Err(e)=>self.cache_get("ranking:previous").await.ok_or(e)?
              }};
            return Ok(aniliberty::ranked_page(all,filter));
        }
        let cache_key = format!(
            "catalog:v2:p={}:l={}:g={:?}:k={:?}:s={:?}:y={:?}:a={:?}:o={:?}",
            filter.page,
            filter.limit,
            filter.genre_id,
            filter.kind,
            filter.status,
            filter.year,
            filter.age_rating,
            filter.sorting
        );
        if let Some(cached) = self.cache_get::<CatalogPage>(&cache_key).await {
            return Ok(cached);
        }

        if Self::is_down(&self.aniliberty_down_until) {
            if let Some(rows) = self.cache_get::<Vec<aniliberty::Ranked>>("ranking:previous").await {
                return Ok(aniliberty::ranked_page(rows, filter));
            }
            let items = self.kodik_popular(filter.limit.clamp(12, 48)).await.unwrap_or_default();
            return Ok(CatalogPage {
                page: filter.page.max(1),
                total_pages: 1,
                total: items.len() as u32,
                items,
            });
        }

        match tokio::time::timeout(Duration::from_secs(5), self.aniliberty.catalog(filter)).await {
            Ok(Ok(page)) => {
                Self::mark_up(&self.aniliberty_down_until);
                self.cache_set(&cache_key, &page, 300).await;
                Ok(page)
            }
            Ok(Err(e)) => {
                Self::mark_down(&self.aniliberty_down_until, 30);
                if let Some(rows) = self.cache_get::<Vec<aniliberty::Ranked>>("ranking:previous").await {
                    return Ok(aniliberty::ranked_page(rows, filter));
                }
                let items = self.kodik_popular(filter.limit.clamp(12, 48)).await.unwrap_or_default();
                if !items.is_empty() {
                    return Ok(CatalogPage {
                        page: filter.page.max(1),
                        total_pages: 1,
                        total: items.len() as u32,
                        items,
                    });
                }
                Err(e)
            }
            Err(_) => {
                Self::mark_down(&self.aniliberty_down_until, 30);
                if let Some(rows) = self.cache_get::<Vec<aniliberty::Ranked>>("ranking:previous").await {
                    return Ok(aniliberty::ranked_page(rows, filter));
                }
                let items = self.kodik_popular(filter.limit.clamp(12, 48)).await.unwrap_or_default();
                Ok(CatalogPage {
                    page: filter.page.max(1),
                    total_pages: 1,
                    total: items.len() as u32,
                    items,
                })
            }
        }
    }

    pub async fn kodik_popular(&self, limit: u32) -> AppResult<Vec<AnimeCard>> {
        let cache_key = format!("kodik:popular:{limit}");
        if let Some(cached) = self.cache_get::<Vec<AnimeCard>>(&cache_key).await {
            return Ok(cached);
        }
        let (Some(token), _) = self.resolve_kodik_token().await else {
            return Ok(vec![]);
        };
        let items = self.kodik.list_popular(&token, limit).await.unwrap_or_default();
        if !items.is_empty() {
            self.cache_set(&cache_key, &items, 600).await;
        }
        Ok(items)
    }

    pub async fn search(&self, query: &str) -> AppResult<Vec<AnimeCard>> {
        let q = query.trim();
        if q.is_empty() {
            return Ok(vec![]);
        }

        let (kodik_token, _) = self.resolve_kodik_token().await;
        let has_kodik = kodik_token.is_some();
        let cache_key = format!("search:v3:{}:k={}", q.to_lowercase(), has_kodik);
        if let Some(cached) = self.cache_get::<Vec<AnimeCard>>(&cache_key).await {
            return Ok(cached);
        }

        let (al_res, kd_res) = tokio::join!(
            async {
                if Self::is_down(&self.aniliberty_down_until) {
                    return Err(AppError::Provider("aniliberty cooldown".into()));
                }
                match tokio::time::timeout(Duration::from_secs(4), self.aniliberty.search(q)).await {
                    Ok(Ok(v)) => {
                        Self::mark_up(&self.aniliberty_down_until);
                        Ok(v)
                    }
                    _ => {
                        Self::mark_down(&self.aniliberty_down_until, 30);
                        Err(AppError::Provider("aniliberty timeout".into()))
                    }
                }
            },
            async {
                if let Some(ref tok) = kodik_token {
                    tokio::time::timeout(Duration::from_secs(4), self.kodik.search_deduped(tok, q))
                        .await
                        .ok()
                        .and_then(|r| r.ok())
                        .unwrap_or_default()
                } else {
                    vec![]
                }
            }
        );

        let mut results = al_res.unwrap_or_default();
        let existing_shiki: HashSet<i64> = results.iter().filter_map(|c| c.shikimori_id).collect();
        let existing_titles: HashSet<String> =
            results.iter().map(|c| c.title.to_lowercase()).collect();

        for card in kd_res {
            let dup_shiki = card
                .shikimori_id
                .map(|id| existing_shiki.contains(&id))
                .unwrap_or(false);
            let dup_title = existing_titles.contains(&card.title.to_lowercase());
            if !dup_shiki && !dup_title {
                results.push(card);
            }
        }

        if results.is_empty() && q.chars().count()>=3 {
            let aliases=self.anilist.alternate_titles(q).await;
            for title in aliases.into_iter().take(3){
                let (a,k)=tokio::join!(self.aniliberty.search(&title),async {
                    if let Some(ref token)=kodik_token {self.kodik.search_deduped(token,&title).await.unwrap_or_default()}else{vec![]}
                });
                for card in a.unwrap_or_default().into_iter().chain(k){
                    if !results.iter().any(|v|v.id==card.id||v.shikimori_id.is_some()&&v.shikimori_id==card.shikimori_id){results.push(card)}
                }
                if results.len()>=8{break}
            }
        }
        let normalized=q.to_lowercase().replace('ё',"е");
        results.sort_by_key(|card|{
            let score=|name:&str|{
                let title=name.to_lowercase().replace('ё',"е");
                if title==normalized{1000}else if title.starts_with(&normalized){800}
                else if title.contains(&normalized){600}
                else {
                    let query:std::collections::HashSet<_>=normalized.chars().collect();
                    let overlap=title.chars().filter(|c|query.contains(c)).count();
                    overlap.min(100)
                }
            };
            std::cmp::Reverse(score(&card.title).max(card.title_en.as_deref().map(score).unwrap_or(0)))
        });
        self.cache_set(&cache_key, &results, 300).await;
        Ok(results)
    }

    /// FAST anime details (<200ms!): NEVER blocks on AniList!
    /// Banner, studios & characters load asynchronously via `anime_extra()`.
    pub async fn anime_details(&self, id: &str) -> AppResult<AnimeDetails> {
        let cache_key = format!("details:fast:v4:{id}");
        if let Some(cached) = self.cache_get::<AnimeDetails>(&cache_key).await {
            return Ok(cached);
        }

        let mut details = if let Some(kodik_id) = id.strip_prefix("kodik:") {
            let (Some(token), _) = self.resolve_kodik_token().await else {
                return Err(AppError::BadRequest(
                    "Kodik API недоступен — проверьте подключение или укажите свой токен в настройках".into(),
                ));
            };
            let (det, _) = self.kodik.get_by_id(&token, kodik_id).await?;
            det
        } else {
            let numeric_id = id
                .parse::<i64>()
                .map_err(|_| AppError::BadRequest(format!("Некорректный ID аниме: {id}")))?;
            let live_res = if Self::is_down(&self.aniliberty_down_until) {
                Err(AppError::Provider("aniliberty cooldown".into()))
            } else {
                match tokio::time::timeout(Duration::from_secs(5), self.aniliberty.release_details(numeric_id)).await {
                    Ok(Ok(d)) => {
                        Self::mark_up(&self.aniliberty_down_until);
                        Ok(d)
                    }
                    Ok(Err(e)) => {
                        Self::mark_down(&self.aniliberty_down_until, 30);
                        Err(e)
                    }
                    Err(_) => {
                        Self::mark_down(&self.aniliberty_down_until, 30);
                        Err(AppError::Provider("AniLiberty временно не отвечает".into()))
                    }
                }
            };
            match live_res {
                Ok(d) => d,
                Err(err) => {
                    // Fallback to locally known metadata (ranking cache / watch history / library)
                    // so Kodik, Alloha, CVH, Aksor & AnimeVost players STILL load even if AniLiberty is down!
                    let fallback_card = self
                        .cache_get::<Vec<aniliberty::Ranked>>("ranking:previous")
                        .await
                        .and_then(|rows| rows.into_iter().find(|r| r.card.id == id).map(|r| r.card))
                        .or_else(|| {
                            self.db.list_library().ok().and_then(|lib| {
                                lib.into_iter().find(|e| e.anime_id == id).map(|e| AnimeCard {
                                    id: e.anime_id,
                                    aniliberty_id: Some(numeric_id),
                                    shikimori_id: None,
                                    mal_id: None,
                                    title: e.title,
                                    title_en: None,
                                    poster: e.poster,
                                    year: None,
                                    kind: "TV".into(),
                                    status: "Вышел".into(),
                                    is_ongoing: false,
                                    rating: e.score.map(|s| s as f64),
                                    shikimori_rating: None,
                                    episodes_total: None,
                                    episodes_aired: None,
                                    age_rating: None,
                                    genres: e.genres,
                                    description: None,
                                    publish_day: None,
                                    publish_day_num: None,
                                    source: "fallback".into(),
                                    airing_at: None,
                                    next_episode: None,
                                })
                            })
                        })
                        .or_else(|| {
                            self.db.list_history().ok().and_then(|hist| {
                                hist.into_iter().find(|h| h.anime_id == id).map(|h| AnimeCard {
                                    id: h.anime_id,
                                    aniliberty_id: Some(numeric_id),
                                    shikimori_id: None,
                                    mal_id: None,
                                    title: h.title,
                                    title_en: None,
                                    poster: h.poster,
                                    year: None,
                                    kind: "TV".into(),
                                    status: "Вышел".into(),
                                    is_ongoing: false,
                                    rating: None,
                                    shikimori_rating: None,
                                    episodes_total: None,
                                    episodes_aired: None,
                                    age_rating: None,
                                    genres: vec![],
                                    description: None,
                                    publish_day: None,
                                    publish_day_num: None,
                                    source: "fallback".into(),
                                    airing_at: None,
                                    next_episode: None,
                                })
                            })
                        });
                    match fallback_card {
                        Some(card) => AnimeDetails {
                            card,
                            banner: None,
                            season: None,
                            average_duration: None,
                            episodes: vec![],
                            franchises: vec![],
                            voice_team: vec![],
                            studios: vec![],
                            characters: vec![],
                            facts: vec![],
                        },
                        None => return Err(err),
                    }
                }
            }
        };

        // Release 10294 carries the external IDs of the 1999 adaptation.
        if id=="10294" && details.card.year==Some(2011) {
            details.card.shikimori_id=Some(11061);
            details.card.mal_id=Some(11061);
        }
        self.cache_set(&cache_key, &details, 1800).await;
        Ok(details)
    }

    /// Async non-blocking enrichment: HD banner, studios, 16 character portraits & AniList facts!
    pub async fn anime_extra(&self, id: &str) -> AppResult<AnimeExtra> {
        let cache_key = format!("extra:v4:{id}");
        if let Some(cached) = self.cache_get::<AnimeExtra>(&cache_key).await {
            return Ok(cached);
        }

        if Self::is_down(&self.anilist_down_until) {
            return Ok(AnimeExtra::empty());
        }

        let details = self.anime_details(id).await?;

        let mut extra = if let Some(mal_id) = details.card.mal_id.or(details.card.shikimori_id) {
            match tokio::time::timeout(Duration::from_millis(2600), self.anilist.enrich_by_mal_id(mal_id)).await {
                Ok(v) => v,
                Err(_) => {
                    Self::mark_down(&self.anilist_down_until, 60);
                    return Ok(AnimeExtra::empty());
                }
            }
        } else {
            AnimeExtra::empty()
        };

        if extra.characters.is_empty() && !Self::is_down(&self.anilist_down_until) {
            if let Some(ref en) = details.card.title_en {
                match tokio::time::timeout(Duration::from_millis(2400), self.anilist.enrich_by_search(en)).await {
                    Ok(by_en) => {
                        if !by_en.characters.is_empty() || by_en.banner.is_some() {
                            extra = by_en;
                        }
                    }
                    Err(_) => {
                        Self::mark_down(&self.anilist_down_until, 60);
                    }
                }
            }
        }
        if extra.characters.is_empty() && !Self::is_down(&self.anilist_down_until) {
            if let Ok(by_ru) = tokio::time::timeout(Duration::from_millis(2200), self.anilist.enrich_by_search(&details.card.title)).await {
                if !by_ru.characters.is_empty() || by_ru.banner.is_some() {
                    extra = by_ru;
                }
            } else {
                Self::mark_down(&self.anilist_down_until, 60);
            }
        }

        if !extra.characters.is_empty() || extra.banner.is_some() {
            self.cache_set(&cache_key, &extra, 86400).await; // 24h TTL
        }
        Ok(extra)
    }

    /// Loads ALL 6 popular players IN PARALLEL: AniLiberty HLS + AnimeVost MP4 + Kodik (smart full eps) + Alloha + CVH + Aksor!
    pub async fn translations(&self, id: &str) -> AppResult<TranslationsResponse> {
        let yummy_id=self.db.get_settings().unwrap_or_default().yummy_id;
        let cache_key = format!("translations:v8:{id}:{yummy_id}");
        if let Some(cached) = self.cache_get::<TranslationsResponse>(&cache_key).await {
            return Ok(cached);
        }

        let details = self.anime_details(id).await?;
        let (kodik_token, kodik_mode) = self.resolve_kodik_token().await;

        let expected_eps = details
            .card
            .episodes_total
            .or(details.card.episodes_aired);

        // Fetch Kodik (smart shiki + title fallback!), AnimeVost MP4, AND Yummy (Alloha + CVH + Aksor) IN PARALLEL with tight timeouts so one slow upstream NEVER stalls players!
        let (kodik_res, vost_res, yummy_res) = tokio::join!(
            async {
                if let Some(ref tok) = kodik_token {
                    match tokio::time::timeout(
                        Duration::from_millis(6000),
                        self.kodik.translations_smart(
                            tok,
                            details.card.shikimori_id,
                            &details.card.title,
                            details.card.title_en.as_deref(),
                            expected_eps,
                        ),
                    )
                    .await
                    {
                        Ok(res) => res,
                        Err(_) => Err(AppError::Provider("Kodik timeout".into())),
                    }
                } else {
                    Err(AppError::Provider("no_token".into()))
                }
            },
            async {
                tokio::time::timeout(
                    Duration::from_millis(2500),
                    self.animevost
                        .find_translation(&details.card.title, details.card.title_en.as_deref()),
                )
                .await
                .ok()
                .flatten()
            },
            async {
                tokio::time::timeout(
                    Duration::from_millis(2200),
                    self.yummy.find_players(
                        if yummy_id.is_empty() { "anirust" } else { &yummy_id },
                        details.card.shikimori_id,
                        &details.card.title,
                        details.card.title_en.as_deref(),
                    ),
                )
                .await
                .unwrap_or_default()
            }
        );

        let mut translations = Vec::new();
        let mut aniliberty_opt: Option<TranslationOption> = None;

        // 1. AniLiberty direct HLS
        if !details.episodes.is_empty() && details.card.source == "aniliberty" {
            let has_1080 = details.episodes.iter().any(|e| e.hls_1080.is_some());
            let opt = TranslationOption {
                id: format!("aniliberty-{}", details.card.id),
                provider: "aniliberty".to_string(),
                title: "AniLiberty • HLS Плеер".to_string(),
                kind: "voice".to_string(),
                quality: if has_1080 {
                    "1080p HLS".to_string()
                } else {
                    "720p HLS".to_string()
                },
                episodes_count: details.episodes.len() as i32,
                embed_url: None,
                episodes: details.episodes.clone(),
            };
            aniliberty_opt = Some(opt.clone());
            translations.push(opt);
        }

        // 2. AnimeVost direct MP4 (720p/480p ad-free!)
        if let Some(vost) = vost_res {
            translations.push(vost);
        }

        // 3. Kodik voiceovers & subtitles (full seasons: 148 HxH, 1159 One Piece, etc.!)
        let (mut kodik_status, mut kodik_message) = if kodik_token.is_none() {
            (
                "no_token".to_string(),
                Some("Kodik отключён — включите авто-токен в настройках.".to_string()),
            )
        } else {
            match kodik_res {
                Ok(list) => {
                    translations.extend(list);
                    ("ok".to_string(), None)
                }
                Err(e) => {
                    let mut retried = Err(e.to_string());
                    if kodik_mode == "auto" {
                        if let Some(fresh_tok) = self.refresh_auto_kodik_token().await {
                            if let Ok(Ok(list)) = tokio::time::timeout(
                                Duration::from_millis(4500),
                                self.kodik.translations_smart(
                                    &fresh_tok,
                                    details.card.shikimori_id,
                                    &details.card.title,
                                    details.card.title_en.as_deref(),
                                    expected_eps,
                                ),
                            )
                            .await
                            {
                                translations.extend(list);
                                retried = Ok(());
                            }
                        }
                    }
                    match retried {
                        Ok(()) => ("ok".to_string(), None),
                        Err(msg) => ("error".to_string(), Some(msg)),
                    }
                }
            }
        };

        // 4. CVH & Aksor popular players (via YummyAnime API)
        translations.extend(yummy_res);

        // 5. Fallback via AniRust-Web if local Kodik errored or nothing returned
        if translations.is_empty()
            || (kodik_status == "error" && !translations.iter().any(|t| t.provider == "kodik"))
        {
            let web_url = format!("https://anirust-web.vercel.app/api/anime/{id}/translations");
            if let Ok(Ok(resp)) =
                tokio::time::timeout(Duration::from_millis(4000), self.http.get(&web_url).send())
                    .await
            {
                if resp.status().is_success() {
                    if let Ok(web_tr) = resp.json::<TranslationsResponse>().await {
                        let existing: std::collections::HashSet<String> =
                            translations.iter().map(|t| t.id.clone()).collect();
                        for tr in web_tr.translations {
                            if !existing.contains(&tr.id) {
                                translations.push(tr);
                            }
                        }
                        if web_tr.kodik_status == "ok" && kodik_status != "ok" {
                            kodik_status = "ok".to_string();
                            kodik_message = None;
                        }
                    }
                }
            }
        }

        // Pick SMART default translation:
        // If AniLiberty has >= 80% of the maximum episode count, prefer AniLiberty HLS (1080p, ad-free, OP/ED skips).
        // Otherwise (e.g. Hunter x Hunter 15 vs 148, One Piece 50 vs 1159!), pick the FULLEST Russian voiceover first!
        let max_eps = translations
            .iter()
            .map(|t| t.episodes_count)
            .max()
            .unwrap_or(0);

        let recommended_id = if let Some(ref al) = aniliberty_opt {
            if max_eps == 0 || al.episodes_count * 100 >= max_eps * 80 {
                Some(al.id.clone())
            } else {
                // Prefer fullest Russian voiceover first, then fullest subtitle
                translations
                    .iter()
                    .filter(|t| t.kind == "voice" && t.episodes_count * 100 >= max_eps * 75)
                    .max_by_key(|t| t.episodes_count)
                    .or_else(|| translations.iter().max_by_key(|t| t.episodes_count))
                    .map(|t| t.id.clone())
            }
        } else {
            translations
                .iter()
                .filter(|t| t.kind == "voice")
                .max_by_key(|t| t.episodes_count)
                .or_else(|| translations.first())
                .map(|t| t.id.clone())
        };

        // Sort so the fullest / recommended translation sits up front cleanly!
        if let Some(ref rec_id) = recommended_id {
            if let Some(pos) = translations.iter().position(|t| &t.id == rec_id) {
                let rec = translations.remove(pos);
                translations.insert(0, rec);
            }
        }

        let response = TranslationsResponse {
            anime_id: id.to_string(),
            shikimori_id: details.card.shikimori_id,
            kodik_status,
            kodik_mode: kodik_mode.to_string(),
            kodik_message,
            recommended_id,
            translations,
        };

        let cache_ttl = if response.translations.is_empty() { 20 } else { 900 };
        self.cache_set(&cache_key, &response, cache_ttl).await;
        Ok(response)
    }

    /// Real current-season airing schedule (AniList live airingSchedules!)
    pub async fn schedule_season(&self) -> AppResult<Vec<ScheduleDay>> {
        let key = "schedule:season:v1";
        if let Some(cached) = self.cache_get::<Vec<ScheduleDay>>(key).await {
            return Ok(cached);
        }
        if Self::is_down(&self.anilist_down_until) {
            return Ok(vec![]);
        }
        let days = match tokio::time::timeout(Duration::from_secs(4), self.anilist.airing_schedule_week()).await {
            Ok(v) => v,
            Err(_) => {
                Self::mark_down(&self.anilist_down_until, 60);
                vec![]
            }
        };
        if days.iter().any(|d| !d.items.is_empty()) {
            self.cache_set(key, &days, 900).await;
        }
        Ok(days)
    }

    /// AniLiberty voiceover release schedule
    pub async fn schedule_aniliberty(&self) -> AppResult<Vec<ScheduleDay>> {
        let key = "schedule:aniliberty:v1";
        if let Some(cached) = self.cache_get::<Vec<ScheduleDay>>(key).await {
            return Ok(cached);
        }
        if Self::is_down(&self.aniliberty_down_until) {
            return Ok(vec![]);
        }
        match tokio::time::timeout(Duration::from_secs(4), self.aniliberty.schedule_week()).await {
            Ok(Ok(days)) => {
                self.cache_set(key, &days, 900).await;
                Ok(days)
            }
            _ => {
                Self::mark_down(&self.aniliberty_down_until, 30);
                Ok(vec![])
            }
        }
    }

    /// Resolves a MAL ID or title (e.g. from the live seasonal airing calendar) to a playable AniLiberty/Kodik ID!
    pub async fn resolve_playable_id(&self, mal_id: Option<i64>, title: &str) -> Option<String> {
        let key = format!("resolve:{:?}:{}", mal_id, title.to_lowercase());
        if let Some(cached) = self.cache_get::<String>(&key).await {
            return Some(cached);
        }

        // 1. Check AniLiberty by title & match mal_id
        if let Ok(al_items) = self.aniliberty.search(title).await {
            if let Some(mid) = mal_id {
                if let Some(found) = al_items
                    .iter()
                    .find(|c| c.mal_id == Some(mid) || c.shikimori_id == Some(mid))
                {
                    self.cache_set(&key, &found.id, 3600).await;
                    return Some(found.id.clone());
                }
            }
            if let Some(first) = al_items.first() {
                if mal_id.is_none() {
                    self.cache_set(&key, &first.id, 3600).await;
                    return Some(first.id.clone());
                }
            }
        }

        // 2. Check Kodik by shikimori_id (= mal_id)
        if let (Some(tok), _) = self.resolve_kodik_token().await {
            if let Some(mid) = mal_id {
                if let Some(kid) = self.kodik.find_first_by_shikimori(&tok, mid).await {
                    self.cache_set(&key, &kid, 3600).await;
                    return Some(kid);
                }
            }
            if let Ok(k_items) = self.kodik.search_deduped(&tok, title).await {
                if let Some(first) = k_items.first() {
                    self.cache_set(&key, &first.id, 3600).await;
                    return Some(first.id.clone());
                }
            }
        }

        None
    }

    pub async fn genres(&self) -> AppResult<Vec<GenreInfo>> {
        let key = "genres:all";
        if let Some(cached) = self.cache_get::<Vec<GenreInfo>>(key).await {
            return Ok(cached);
        }
        if !Self::is_down(&self.aniliberty_down_until) {
            if let Ok(Ok(genres)) = tokio::time::timeout(Duration::from_secs(4), self.aniliberty.genres()).await {
                if !genres.is_empty() {
                    self.cache_set(key, &genres, 86400).await;
                    return Ok(genres);
                }
            }
        }
        Ok(vec![])
    }

    pub async fn random_anime(&self) -> AppResult<AnimeCard> {
        use std::collections::VecDeque;
        use std::sync::atomic::{AtomicU64,Ordering};
        static RECENT:tokio::sync::Mutex<VecDeque<String>>=tokio::sync::Mutex::const_new(VecDeque::new());
        static SEQUENCE:AtomicU64=AtomicU64::new(0);
        let mut recent=RECENT.lock().await;
        let first=self.catalog(&CatalogFilter{page:1,limit:24,sorting:Some("FRESH_AT_DESC".into()),..Default::default()}).await?;
        let total=first.total_pages.max(1);
        for attempt in 0..20u64 {
            let tick=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos() as u64;
            let mut x=tick ^ SEQUENCE.fetch_add(1,Ordering::Relaxed).wrapping_mul(0x9E3779B97F4A7C15) ^ attempt;
            x^=x>>30;x=x.wrapping_mul(0xBF58476D1CE4E5B9);x^=x>>27;x=x.wrapping_mul(0x94D049BB133111EB);x^=x>>31;
            let page_num=(x%total as u64) as u32+1;
            let page=if page_num==1{first.clone()}else{self.catalog(&CatalogFilter{page:page_num,limit:24,sorting:Some("FRESH_AT_DESC".into()),..Default::default()}).await?};
            if page.items.is_empty(){continue}
            let start=(x as usize)%page.items.len();
            if let Some(card)=page.items.iter().cycle().skip(start).take(page.items.len()).find(|c|!recent.contains(&c.id)).cloned(){
                recent.push_back(card.id.clone());
                if recent.len()>100{recent.pop_front();}
                return Ok(card)
            }
        }
        Err(AppError::NotFound("Не удалось подобрать случайное аниме".into()))
    }
}
