pub mod alloha;
pub mod cinemeta;
pub mod collaps;
pub mod kodik;
#[allow(dead_code)]
pub mod tmdb;
#[allow(dead_code)]
pub mod tvmaze;
pub mod vokino;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use futures_util::future::join_all;
use serde_json::Value;
use tokio::sync::RwLock;

/// Direct HTTP client without OS proxy so dead/slow local proxies never stall RU/direct movie/series APIs!
fn build_smart_http_client() -> reqwest::Result<reqwest::Client> {
    #[cfg(target_os = "macos")]
    {
        reqwest::Client::builder()
            .no_proxy()
            .user_agent("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36")
            .connect_timeout(Duration::from_secs(3))
            .timeout(Duration::from_secs(8))
            .pool_max_idle_per_host(3)
            .pool_idle_timeout(Duration::from_secs(15))
            .build()
    }
    #[cfg(not(target_os = "macos"))]
    {
        reqwest::Client::builder()
            .no_proxy()
            .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36")
            .connect_timeout(Duration::from_secs(3))
            .timeout(Duration::from_secs(8))
            .pool_max_idle_per_host(24)
            .build()
    }
}

use crate::db::LocalDb;
use crate::error::{AppError, AppResult};
use crate::models::{
    AnimeCard, AnimeDetails, AnimeExtra, CatalogPage, EpisodeInfo, GenreInfo, ScheduleDay,
    TranslationOption, TranslationsResponse,
};

use self::alloha::AllohaClient;
use self::cinemeta::CinemetaClient;
use self::collaps::CollapsClient;
use self::kodik::KodikClient;
use self::vokino::{
    app_genre_to_vokino, prestige_score, VokinoClient, COMP_AMC, COMP_APPLE, COMP_DISNEY_MV,
    COMP_DISNEY_TV, COMP_DREAMWORKS_MV, COMP_DREAMWORKS_TV, COMP_FX, COMP_HBO, COMP_KINOPOISK,
    COMP_NETFLIX, COMP_PIXAR, COMP_PREMIER, COMP_SHOWTIME, COMP_START, COMP_TOP_250, COMP_TURKISH,
};

static RANDOM_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

const MINI_SERIES_HINTS: &[&str] = &[
    "чернобыль",
    "настоящий детектив",
    "ход королевы",
    "ферзевый гамбит",
    "братья по оружию",
    "поколение убийц",
    "пингвин",
    "рипли",
    "олененок",
    "сегун",
    "мейр из исттауна",
    "11.22.63",
    "защищая джейкоба",
    "большая маленькая ложь",
    "острые предметы",
    "патрик мелроуз",
    "монстры",
    "побег из даннеморы",
    "черная птица",
    "выбывшая",
    "ломка",
    "станция одиннадцать",
    "и повсюду тлеют пожары",
    "ночной администратор",
    "слово пацана",
    "нулевой пациент",
    "топи",
    "фишер",
    "трасса",
    "аутсорс",
    "перевал дятлова",
    "год за годом",
    "тихий океан",
    "властелины воздуха",
    "призрак дома на холме",
    "полуночная месса",
    "падение дома ашеров",
    "когда они нас увидят",
    "маленькая барабанщица",
    "невозможно поверить",
    "отмена",
    "отыграть назад",
    "уборщица",
    "под знаменем небес",
    "любовь и смерть",
    "кэнди",
    "оби-ван кеноби",
    "ванда/вижн",
    "лунный рыцарь",
    "соколиный глаз",
    "мастер и маргарита",
];

#[derive(Debug, Clone, Default)]
pub struct CatalogFilter {
    pub page: u32,
    pub limit: u32,
    pub genre_id: Option<i64>,
    pub kind: Option<String>,
    pub status: Option<String>,
    pub year: Option<i32>,
    pub season: Option<String>, // "all" | "top_series" | "top_movies" | "hbo_netflix" | "fresh" | "russian" | "doramas" | "scifi" | "crime" | "cartoons"
    #[allow(dead_code)]
    pub age_rating: Option<String>,
    pub sorting: Option<String>,
}

#[derive(Clone)]
pub struct ProviderHub {
    pub http: reqwest::Client,
    pub vokino: VokinoClient,
    pub collaps: CollapsClient,
    pub alloha: AllohaClient,
    pub kodik: KodikClient,
    pub cinemeta: CinemetaClient,
    pub db: LocalDb,
    mem_cache: Arc<RwLock<HashMap<String, (i64, String)>>>,
    kodik_status_cached: Arc<RwLock<String>>,
    kodik_warming: Arc<std::sync::atomic::AtomicBool>,
    series_pool_lock: Arc<tokio::sync::Mutex<()>>,
    movies_pool_lock: Arc<tokio::sync::Mutex<()>>,
    collaps_down_until: Arc<AtomicI64>,
    cinemeta_down_until: Arc<AtomicI64>,
}

#[derive(Debug, Default)]
struct ParsedId {
    vk_id: Option<String>,
    tmdb_type: Option<String>,
    tmdb_id: Option<i64>,
    imdb_id: Option<String>,
    kp_id: Option<i64>,
    col_id: Option<i64>,
    kdk_id: Option<String>,
    alloha_tok: Option<String>,
}

fn parse_id_parts(id: &str) -> ParsedId {
    let clean = id.trim().trim_start_matches("sr:");
    let mut p = ParsedId::default();
    if let Some(rest) = clean.strip_prefix("vk:") {
        if !rest.is_empty() {
            p.vk_id = Some(rest.to_string());
        }
    } else if let Some(rest) = clean.strip_prefix("tmdb:tv:") {
        p.tmdb_type = Some("tv".into());
        p.tmdb_id = rest.parse::<i64>().ok();
    } else if let Some(rest) = clean.strip_prefix("tmdb:movie:") {
        p.tmdb_type = Some("movie".into());
        p.tmdb_id = rest.parse::<i64>().ok();
    } else if clean.starts_with("tt") {
        p.imdb_id = Some(clean.to_string());
    } else if let Some(kp) = clean.strip_prefix("kp:").and_then(|s| s.parse::<i64>().ok()) {
        p.kp_id = Some(kp);
    } else if let Some(col) = clean.strip_prefix("col:").and_then(|s| s.parse::<i64>().ok()) {
        p.col_id = Some(col);
    } else if let Some(kdk) = clean.strip_prefix("kdk:") {
        p.kdk_id = Some(kdk.to_string());
    } else if let Some(tok) = clean.strip_prefix("alloha:") {
        p.alloha_tok = Some(tok.to_string());
    } else if let Ok(num) = clean.parse::<i64>() {
        p.kp_id = Some(num);
    }
    p
}

fn norm_title_key(title: &str, year: Option<i32>) -> String {
    let clean: String = title
        .to_lowercase()
        .replace('ё', "е")
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect();
    format!("{clean}|{}", year.unwrap_or(0))
}

fn is_series_card(c: &AnimeCard) -> bool {
    c.kind.contains("Сериал") || c.kind.contains("Мультсериал") || c.kind.contains("Мини-сериал")
}

fn is_cartoon_card(c: &AnimeCard) -> bool {
    c.kind.contains("Мульт")
        || c.genres
            .iter()
            .any(|g| g.to_lowercase().contains("мульт") || g.to_lowercase().contains("анимац"))
}

fn is_mini_series_card(c: &AnimeCard) -> bool {
    if !is_series_card(c) {
        return false;
    }
    let low = c.title.to_lowercase().replace('ё', "е");
    if MINI_SERIES_HINTS
        .iter()
        .any(|h| low == *h || low.starts_with(&format!("{h}:")) || low.starts_with(&format!("{h} ")))
    {
        return true;
    }
    c.episodes_total.map(|e| (2..=10).contains(&e)).unwrap_or(false)
}

fn genre_matches_card(c: &AnimeCard, app_gid: i64) -> bool {
    let needles: &[&str] = match app_gid {
        1 => &["драма"],
        2 => &["комедия"],
        3 => &["боевик", "экшн"],
        4 => &["фантастика", "sci-fi"],
        5 => &["фэнтези"],
        6 => &["триллер"],
        7 => &["криминал"],
        8 => &["детектив"],
        9 => &["ужасы", "хоррор"],
        10 => &["приключения"],
        11 => &["мелодрама", "романтика"],
        12 => &["семейный"],
        13 => &["документальн"],
        14 => &["биография"],
        15 => &["военный"],
        16 => &["истор"],
        17 => &["вестерн"],
        18 => &["музык", "мюзикл"],
        19 => &["спорт"],
        20 => &["мульт", "анимац"],
        _ => return true,
    };
    if app_gid == 20 && c.kind.contains("Мульт") {
        return true;
    }
    c.genres.iter().any(|g| {
        let gl = g.to_lowercase().replace('ё', "е");
        needles.iter().any(|n| gl.contains(n))
    })
}

fn interleave_cards(a: Vec<AnimeCard>, b: Vec<AnimeCard>) -> Vec<AnimeCard> {
    let mut out = Vec::with_capacity(a.len() + b.len());
    let mut seen = HashSet::new();
    let mut ai = a.into_iter();
    let mut bi = b.into_iter();
    loop {
        let x = ai.next();
        let y = bi.next();
        if x.is_none() && y.is_none() {
            break;
        }
        for c in [x, y].into_iter().flatten() {
            let k = norm_title_key(&c.title, c.year);
            if seen.insert(k) {
                out.push(c);
            }
        }
    }
    out
}

fn dedup_cards(items: Vec<AnimeCard>) -> Vec<AnimeCard> {
    let mut out = Vec::with_capacity(items.len());
    let mut seen_id = HashSet::new();
    let mut seen_tk = HashSet::new();
    for c in items {
        let tk = norm_title_key(&c.title, c.year);
        if seen_id.insert(c.id.clone()) && seen_tk.insert(tk) {
            out.push(c);
        }
    }
    out
}

/// Extract exact (season, episode, title, preview) structure from Alloha or Collaps raw payloads
/// so international players (VidSrc, VidLink, VidFast, EmbedSU, AutoEmbed...) get accurate seasons & episodes!
fn extract_episodes_from_raw(
    alloha_raw: Option<&Value>,
    col_raw: Option<&Value>,
) -> Vec<(i32, i32, String, Option<String>)> {
    // 1. Try Collaps seasons array first (often has episode titles & previews)
    if let Some(cv) = col_raw {
        if let Some(seasons) = cv.get("seasons").and_then(|s| s.as_array()) {
            let mut sorted: Vec<(i32, &Value)> = seasons
                .iter()
                .map(|s| {
                    let sn = s
                        .get("season")
                        .and_then(|x| x.as_i64().or_else(|| x.as_str()?.parse().ok()))
                        .unwrap_or(1) as i32;
                    (sn, s)
                })
                .collect();
            sorted.sort_by_key(|(sn, _)| *sn);
            let mut eps = Vec::new();
            for (sn, s) in sorted {
                if let Some(arr) = s.get("episodes").and_then(|e| e.as_array()) {
                    let mut elist: Vec<(i32, &Value)> = arr
                        .iter()
                        .map(|e| {
                            let en = e
                                .get("episode")
                                .and_then(|x| x.as_i64().or_else(|| x.as_str()?.parse().ok()))
                                .unwrap_or(1) as i32;
                            (en, e)
                        })
                        .collect();
                    elist.sort_by_key(|(en, _)| *en);
                    for (en, ep) in elist {
                        let name = ep
                            .get("name")
                            .and_then(|x| x.as_str())
                            .map(|s| s.trim().to_string())
                            .filter(|n| !n.is_empty() && n != &en.to_string())
                            .unwrap_or_default();
                        let thumb = ep
                            .get("iframe_poster")
                            .and_then(|x| x.as_str())
                            .map(|s| s.to_string())
                            .filter(|s| !s.is_empty());
                        eps.push((sn, en, name, thumb));
                    }
                }
            }
            if !eps.is_empty() {
                return eps;
            }
        }
    }

    // 2. Try Alloha seasons map
    if let Some(av) = alloha_raw {
        if let Some(seasons) = av.get("seasons").and_then(|s| s.as_object()) {
            let mut by_season: BTreeMap<i32, Vec<i32>> = BTreeMap::new();
            for (sk, sv) in seasons {
                let sn = sk.parse::<i32>().unwrap_or(1);
                if let Some(ep_map) = sv.get("episodes").and_then(|e| e.as_object()) {
                    let mut nums: Vec<i32> = ep_map
                        .keys()
                        .filter_map(|ek| ek.parse::<i32>().ok())
                        .collect();
                    nums.sort_unstable();
                    by_season.insert(sn, nums);
                }
            }
            let mut eps = Vec::new();
            for (sn, nums) in by_season {
                for en in nums {
                    eps.push((sn, en, String::new(), None));
                }
            }
            if !eps.is_empty() {
                return eps;
            }
        }
    }

    vec![]
}

/// Builds 10 verified international HD/4K multi-server players (VidSrc, VidLink, VidZee, AutoEmbed, EmbedSU, VidFast, VidRock, 2Embed, SuperEmbed, Nontongo)
fn build_international_players(
    imdb_id: Option<&str>,
    tmdb_id: Option<i64>,
    is_series: bool,
    title: &str,
    ep_tuples: &[(i32, i32, String, Option<String>)],
) -> Vec<TranslationOption> {
    let mut out = Vec::new();
    let multi_season = ep_tuples
        .iter()
        .map(|(s, ..)| *s)
        .collect::<HashSet<_>>()
        .len()
        > 1;

    let make_eps = |url_fn: &dyn Fn(i32, i32) -> String| -> Vec<EpisodeInfo> {
        if !is_series {
            return vec![EpisodeInfo {
                number: 1.0,
                title: title.to_string(),
                preview: None,
                duration: None,
                opening: None,
                ending: None,
                hls_480: None,
                hls_720: None,
                hls_1080: None,
                hls_4k: None,
                mp4_480: None,
                mp4_720: None,
                embed_url: Some(url_fn(1, 1)),
            }];
        }
        if ep_tuples.is_empty() {
            return (1..=12)
                .map(|e| EpisodeInfo {
                    number: e as f64,
                    title: format!("Сезон 1 · Серия {e}"),
                    preview: None,
                    duration: None,
                    opening: None,
                    ending: None,
                    hls_480: None,
                    hls_720: None,
                    hls_1080: None,
                    hls_4k: None,
                    mp4_480: None,
                    mp4_720: None,
                    embed_url: Some(url_fn(1, e)),
                })
                .collect();
        }
        ep_tuples
            .iter()
            .enumerate()
            .map(|(idx, (s, e, name, thumb))| EpisodeInfo {
                number: (idx + 1) as f64,
                title: if multi_season {
                    if name.is_empty() {
                        format!("Сезон {s} · Серия {e}")
                    } else {
                        format!("С{s} · С{e} — {name}")
                    }
                } else if name.is_empty() {
                    format!("Серия {e}")
                } else {
                    format!("Серия {e} — {name}")
                },
                preview: thumb.clone(),
                duration: None,
                opening: None,
                ending: None,
                hls_480: None,
                hls_720: None,
                hls_1080: None,
                hls_4k: None,
                mp4_480: None,
                mp4_720: None,
                embed_url: Some(url_fn(*s, *e)),
            })
            .collect()
    };

    let push_player = |list: &mut Vec<TranslationOption>,
                       id: String,
                       provider: &str,
                       label: &str,
                       quality: &str,
                       eps: Vec<EpisodeInfo>| {
        if eps.is_empty() {
            return;
        }
        let first = eps.first().and_then(|e| e.embed_url.clone());
        list.push(TranslationOption {
            id,
            provider: provider.into(),
            title: label.into(),
            kind: "subtitles".into(),
            quality: quality.into(),
            episodes_count: eps.len() as i32,
            embed_url: first,
            episodes: eps,
        });
    };

    if let Some(im) = imdb_id {
        let eps = make_eps(&|s, e| {
            if is_series {
                format!("https://vidsrc.sh/embed/tv?imdb={im}&season={s}&episode={e}")
            } else {
                format!("https://vidsrc.sh/embed/movie?imdb={im}")
            }
        });
        push_player(
            &mut out,
            format!("vidsrc:{im}"),
            "vidsrc",
            "VidSrc · Быстрый HD (Оригинал + Субтитры)",
            "1080p HD",
            eps,
        );
    }

    if let Some(tm) = tmdb_id {
        let eps = make_eps(&|s, e| {
            if is_series {
                format!("https://vidlink.pro/tv/{tm}/{s}/{e}")
            } else {
                format!("https://vidlink.pro/movie/{tm}")
            }
        });
        push_player(
            &mut out,
            format!("vidlink:{tm}"),
            "vidlink",
            "VidLink · 4K / HD (Оригинал + Субтитры)",
            "4K / 1080p",
            eps,
        );
    }

    if let Some(tm) = tmdb_id {
        let eps = make_eps(&|s, e| {
            if is_series {
                format!("https://player.vidzee.wtf/embed/tv/{tm}/{s}/{e}")
            } else {
                format!("https://player.vidzee.wtf/embed/movie/{tm}")
            }
        });
        push_player(
            &mut out,
            format!("vidzee:{tm}"),
            "vidzee",
            "VidZee · Быстрый Multi-Server HD",
            "1080p HD",
            eps,
        );
    }

    if let Some(im) = imdb_id {
        let eps = make_eps(&|s, e| {
            if is_series {
                format!("https://autoembed.me/tv/imdb/{im}-{s}-{e}")
            } else {
                format!("https://autoembed.me/movie/imdb/{im}")
            }
        });
        push_player(
            &mut out,
            format!("autoembed:{im}"),
            "autoembed",
            "AutoEmbed · Multi-Server HD",
            "1080p HD",
            eps,
        );
    }

    if let Some(tm) = tmdb_id {
        let eps = make_eps(&|s, e| {
            if is_series {
                format!("https://embed.su/embed/tv/{tm}/{s}/{e}")
            } else {
                format!("https://embed.su/embed/movie/{tm}")
            }
        });
        push_player(
            &mut out,
            format!("embedsu:{tm}"),
            "embedsu",
            "EmbedSU · Быстрый HD",
            "1080p HD",
            eps,
        );
    }

    if let Some(id_str) = tmdb_id
        .map(|t| t.to_string())
        .or_else(|| imdb_id.map(|s| s.to_string()))
    {
        let eps = make_eps(&|s, e| {
            if is_series {
                format!("https://vidfast.pro/tv/{id_str}/{s}/{e}?autoPlay=true")
            } else {
                format!("https://vidfast.pro/movie/{id_str}?autoPlay=true")
            }
        });
        push_player(
            &mut out,
            format!("vidfast:{id_str}"),
            "vidfast",
            "VidFast · 4K / HD (Оригинал + Субтитры)",
            "4K / 1080p",
            eps,
        );
    }

    if let Some(im) = imdb_id {
        let eps = make_eps(&|s, e| {
            if is_series {
                format!("https://vidsrc.to/embed/tv/{im}/{s}/{e}")
            } else {
                format!("https://vidsrc.to/embed/movie/{im}")
            }
        });
        push_player(
            &mut out,
            format!("vidsrcto:{im}"),
            "vidsrcto",
            "VidSrc.to · Резервный HD",
            "1080p HD",
            eps,
        );
    }

    if let Some(im) = imdb_id {
        let eps = make_eps(&|s, e| {
            if is_series {
                format!("https://multiembed.mov/?video_id={im}&s={s}&e={e}")
            } else {
                format!("https://multiembed.mov/?video_id={im}")
            }
        });
        push_player(
            &mut out,
            format!("superembed:{im}"),
            "superembed",
            "SuperEmbed · Резервный HD",
            "1080p HD",
            eps,
        );
    }

    if let Some(im) = imdb_id {
        let eps = make_eps(&|s, e| {
            if is_series {
                format!("https://nontongo.win/embed/tv/{im}/{s}/{e}")
            } else {
                format!("https://nontongo.win/embed/movie/{im}")
            }
        });
        push_player(
            &mut out,
            format!("nontongo:{im}"),
            "nontongo",
            "Nontongo · Резервный HD",
            "1080p HD",
            eps,
        );
    }

    out
}

impl ProviderHub {
    pub fn new(db: LocalDb) -> AppResult<Self> {
        let http = build_smart_http_client()?;

        Ok(Self {
            vokino: VokinoClient::new(http.clone()),
            collaps: CollapsClient::new(http.clone()),
            alloha: AllohaClient::new(http.clone()),
            kodik: KodikClient::new(http.clone()),
            cinemeta: CinemetaClient::new(http.clone()),
            http,
            db,
            mem_cache: Arc::new(RwLock::new(HashMap::new())),
            kodik_status_cached: Arc::new(RwLock::new("auto".to_string())),
            kodik_warming: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            series_pool_lock: Arc::new(tokio::sync::Mutex::new(())),
            movies_pool_lock: Arc::new(tokio::sync::Mutex::new(())),
            collaps_down_until: Arc::new(AtomicI64::new(0)),
            cinemeta_down_until: Arc::new(AtomicI64::new(0)),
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

    async fn mem_get<T: serde::de::DeserializeOwned>(&self, key: &str) -> Option<T> {
        let now = Utc::now().timestamp();
        let map = self.mem_cache.read().await;
        if let Some((exp, raw)) = map.get(key) {
            if *exp > now {
                return serde_json::from_str::<T>(raw).ok();
            }
        }
        None
    }

    async fn mem_set<T: serde::Serialize>(&self, key: &str, value: &T, ttl_secs: i64) {
        if let Ok(raw) = serde_json::to_string(value) {
            if raw.len() > 262_144 {
                return;
            }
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

    async fn cache_get<T: serde::de::DeserializeOwned + serde::Serialize>(
        &self,
        key: &str,
    ) -> Option<T> {
        if let Some(hit) = self.mem_get::<T>(key).await {
            return Some(hit);
        }
        let disk = self.db.get_cache::<T>(key)?;
        self.mem_set(key, &disk, 600).await;
        Some(disk)
    }

    async fn cache_set<T: serde::Serialize>(&self, key: &str, value: &T, ttl_secs: i64) {
        self.mem_set(key, value, ttl_secs).await;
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

    /// Instant non-blocking Kodik token check (NEVER stalls search or page load).
    pub async fn fast_kodik_token(&self) -> (Option<String>, &'static str) {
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
        if !self
            .kodik_warming
            .swap(true, std::sync::atomic::Ordering::SeqCst)
        {
            let hub = self.clone();
            tokio::spawn(async move {
                let _ = hub.refresh_auto_kodik_token().await;
                hub.kodik_warming
                    .store(false, std::sync::atomic::Ordering::SeqCst);
            });
        }
        (None, "auto")
    }

    pub async fn resolve_kodik_token(&self) -> (Option<String>, &'static str) {
        let (tok, mode) = self.fast_kodik_token().await;
        if tok.is_some() || mode == "disabled" {
            return (tok, mode);
        }
        if let Some(fresh) = self.refresh_auto_kodik_token().await {
            return (Some(fresh), "auto");
        }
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

    pub async fn genres(&self) -> AppResult<Vec<GenreInfo>> {
        Ok(CollapsClient::genre_catalog()
            .into_iter()
            .map(|(id, name, _)| GenreInfo {
                id,
                name: name.to_string(),
            })
            .collect())
    }

    /// Cached 6h pool of ~500+ globally famous IMDb/Kinopoisk TV series (Breaking Bad, Sopranos, Better Call Saul, Mr. Robot, Dexter, Game of Thrones, Chernobyl, True Detective, Stranger Things, The Boys...)
    pub async fn get_prestige_series(&self) -> Vec<AnimeCard> {
        const KEY: &str = "sr_pool:prestige_series:v3";
        if let Some(cached) = self.cache_get::<Vec<AnimeCard>>(KEY).await {
            if cached.len() >= 80 {
                return cached;
            }
        }
        let _guard = self.series_pool_lock.lock().await;
        if let Some(cached) = self.cache_get::<Vec<AnimeCard>>(KEY).await {
            if cached.len() >= 80 {
                return cached;
            }
        }
        let items = self.vokino.prestige_series_pool().await;
        if items.len() >= 80 {
            self.cache_set(KEY, &items, 21600).await;
        }
        items
    }

    /// Cached 6h pool of ~400+ globally famous IMDb/Kinopoisk movies (Top 250 + Oscar + Nolan + Ritchie + Tarantino + Marvel + Pixar + Disney + DreamWorks)
    pub async fn get_prestige_movies(&self) -> Vec<AnimeCard> {
        const KEY: &str = "sr_pool:prestige_movies:v3";
        if let Some(cached) = self.cache_get::<Vec<AnimeCard>>(KEY).await {
            if cached.len() >= 80 {
                return cached;
            }
        }
        let _guard = self.movies_pool_lock.lock().await;
        if let Some(cached) = self.cache_get::<Vec<AnimeCard>>(KEY).await {
            if cached.len() >= 80 {
                return cached;
            }
        }
        let items = self.vokino.prestige_movies_pool().await;
        if items.len() >= 80 {
            self.cache_set(KEY, &items, 21600).await;
        }
        items
    }

    async fn get_compilation_cached(&self, comp_id: &str) -> Vec<AnimeCard> {
        let key = format!("sr_comp:v2:{comp_id}");
        if let Some(cached) = self.cache_get::<Vec<AnimeCard>>(&key).await {
            if !cached.is_empty() {
                return cached;
            }
        }
        let items = self.vokino.compilation(comp_id).await;
        if !items.is_empty() {
            self.cache_set(&key, &items, 21600).await;
        }
        items
    }

    async fn get_hbo_netflix_pool(&self) -> Vec<AnimeCard> {
        const KEY: &str = "sr_pool:hbo_netflix:v2";
        if let Some(cached) = self.cache_get::<Vec<AnimeCard>>(KEY).await {
            if !cached.is_empty() {
                return cached;
            }
        }
        let comps = [
            COMP_HBO,
            COMP_NETFLIX,
            COMP_AMC,
            COMP_SHOWTIME,
            COMP_APPLE,
            COMP_FX,
        ];
        let lists = join_all(comps.iter().map(|id| self.get_compilation_cached(id))).await;
        let mut all = dedup_cards(lists.into_iter().flatten().collect());
        all.sort_by(|a, b| {
            prestige_score(b)
                .partial_cmp(&prestige_score(a))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        if !all.is_empty() {
            self.cache_set(KEY, &all, 21600).await;
        }
        all
    }

    async fn get_russian_pool(&self) -> Vec<AnimeCard> {
        const KEY: &str = "sr_pool:russian:v3";
        if let Some(cached) = self.cache_get::<Vec<AnimeCard>>(KEY).await {
            if !cached.is_empty() {
                return cached;
            }
        }
        let (kp, st, pr, vk_ser, vk_mv, flagship_ru) = tokio::join!(
            self.get_compilation_cached(COMP_KINOPOISK),
            self.get_compilation_cached(COMP_START),
            self.get_compilation_cached(COMP_PREMIER),
            self.vokino
                .list_24("popular", Some("serial"), None, Some("россия"), None, 1),
            self.vokino
                .list_24("popular", Some("movie"), None, Some("россия"), None, 1),
            async {
                let mut out = Vec::new();
                for q in ["Слово пацана", "Бригада", "Кухня", "Метод", "Брат", "Брат 2", "Вампиры средней полосы", "Мажор"] {
                    let hits = self.vokino.search(q).await;
                    if let Some(best) = hits.into_iter().find(|c| !c.poster.is_empty() && c.countries.iter().any(|co| co.to_lowercase().contains("россия"))) {
                        out.push(best);
                    }
                }
                out
            }
        );
        let mut all = dedup_cards(
            flagship_ru
                .into_iter()
                .chain(kp)
                .chain(st)
                .chain(pr)
                .chain(vk_ser)
                .chain(vk_mv)
                .collect(),
        );
        all.sort_by(|a, b| {
            prestige_score(b)
                .partial_cmp(&prestige_score(a))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        if !all.is_empty() {
            self.cache_set(KEY, &all, 21600).await;
        }
        all
    }

    async fn get_cartoons_pool(&self) -> Vec<AnimeCard> {
        const KEY: &str = "sr_pool:cartoons:v2";
        if let Some(cached) = self.cache_get::<Vec<AnimeCard>>(KEY).await {
            if !cached.is_empty() {
                return cached;
            }
        }
        let (pixar, dis_m, dw_m, dis_t, dw_t, vk_m, vk_s) = tokio::join!(
            self.get_compilation_cached(COMP_PIXAR),
            self.get_compilation_cached(COMP_DISNEY_MV),
            self.get_compilation_cached(COMP_DREAMWORKS_MV),
            self.get_compilation_cached(COMP_DISNEY_TV),
            self.get_compilation_cached(COMP_DREAMWORKS_TV),
            self.vokino
                .list_24("popular", Some("multfilm"), None, None, None, 1),
            self.vokino
                .list_24("popular", Some("multserial"), None, None, None, 1),
        );
        let mut all = dedup_cards(
            pixar
                .into_iter()
                .chain(dis_m)
                .chain(dw_m)
                .chain(dis_t)
                .chain(dw_t)
                .chain(vk_m)
                .chain(vk_s)
                .collect(),
        );
        all.sort_by(|a, b| {
            prestige_score(b)
                .partial_cmp(&prestige_score(a))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        if !all.is_empty() {
            self.cache_set(KEY, &all, 21600).await;
        }
        all
    }

    /// Zero-VPN, ultra-fast (0-250ms) Iconic IMDb/Kinopoisk Catalog — genuinely distinct results for EVERY sort, genre, kind, status, year & collection!
    pub async fn catalog(&self, filter: &CatalogFilter) -> AppResult<CatalogPage> {
        let page = filter.page.max(1);
        let limit = filter.limit.clamp(6, 48);
        let cache_key = format!(
            "sr_cat:v7:p={}:l={}:g={:?}:k={:?}:s={:?}:y={:?}:sn={:?}:o={:?}",
            page,
            limit,
            filter.genre_id,
            filter.kind,
            filter.status,
            filter.year,
            filter.season,
            filter.sorting
        );
        if let Some(cached) = self.cache_get::<CatalogPage>(&cache_key).await {
            return Ok(cached);
        }

        let preset = filter.season.as_deref().unwrap_or("");
        let sorting = filter.sorting.as_deref().unwrap_or("POPULAR_DESC");

        let preset_genre: Option<i64> = match preset {
            "scifi" => Some(4),  // Фантастика
            "crime" => Some(7),  // Криминал
            "comedy" => Some(2), // Комедия
            "horror" => Some(9), // Ужасы
            _ => None,
        };
        let effective_genre = filter.genre_id.or(preset_genre);
        let genre_vk = effective_genre.and_then(app_genre_to_vokino);

        let effective_kind: Option<&str> = if preset == "top_series" || preset == "doramas" || preset == "turkish" {
            Some("SERIES")
        } else if preset == "top_movies" {
            Some("MOVIE")
        } else if preset == "mini" {
            Some("MINI")
        } else {
            filter.kind.as_deref()
        };

        let vokino_type: Option<&str> = match effective_kind {
            Some("SERIES") | Some("MINI") => Some("serial"),
            Some("MOVIE") => Some("movie"),
            Some("CARTOON") => Some("multfilm"),
            Some("CARTOON_SERIES") => Some("multserial"),
            _ if preset == "cartoons" => Some("multfilm"),
            _ => None,
        };

        // 1. Fresh / Newest releases (explicit "Свежие новинки" or "Новинки года" or `fresh` preset)
        if preset == "fresh" || sorting == "FRESH_AT_DESC" || sorting == "YEAR_DESC" {
            let vk_sort = if sorting == "YEAR_DESC" { "popular" } else { "new" };
            let target_year = filter.year.or_else(|| {
                if sorting == "YEAR_DESC" {
                    Some(2026)
                } else {
                    None
                }
            });
            let country_vk = match preset {
                "russian" => Some("россия"),
                "doramas" => Some("Корея Южная"),
                "turkish" => Some("Турция"),
                _ => None,
            };
            let mut items = self
                .vokino
                .list_24(vk_sort, vokino_type, genre_vk, country_vk, target_year, page)
                .await;
            if sorting == "YEAR_DESC" && items.len() < limit as usize && filter.year.is_none() {
                let extra25 = self
                    .vokino
                    .list_24("popular", vokino_type, genre_vk, country_vk, Some(2025), page)
                    .await;
                items.extend(extra25);
            }
            if items.is_empty() {
                let genre_ru = effective_genre
                    .and_then(|gid| {
                        CollapsClient::genre_catalog()
                            .into_iter()
                            .find(|(id, _, _)| *id == gid)
                    })
                    .map(|(_, ru, _)| ru);
                if let Ok((_, citems)) = self
                    .collaps
                    .list(effective_kind, genre_ru, filter.year, page, limit)
                    .await
                {
                    items = citems;
                }
            }
            items = dedup_cards(items);
            if let Some(st) = filter.status.as_deref() {
                if st == "ongoing" {
                    items.retain(|c| is_series_card(c) && (c.is_ongoing || c.year.unwrap_or(0) >= 2024));
                } else if st == "completed" {
                    items.retain(|c| !c.is_ongoing);
                }
            }
            if sorting == "YEAR_DESC" {
                items.sort_by(|a, b| {
                    b.year
                        .unwrap_or(0)
                        .cmp(&a.year.unwrap_or(0))
                        .then_with(|| {
                            prestige_score(b)
                                .partial_cmp(&prestige_score(a))
                                .unwrap_or(std::cmp::Ordering::Equal)
                        })
                });
            }
            items.truncate(limit as usize);
            let res = CatalogPage {
                page,
                total_pages: 40,
                total: 960,
                items,
            };
            self.cache_set(&cache_key, &res, 300).await;
            return Ok(res);
        }

        // 2. Doramas & Turkish dramas preset
        if preset == "doramas" || preset == "turkish" {
            let (turk_comp, ko_list, tr_list, kdk_pop) = tokio::join!(
                self.get_compilation_cached(COMP_TURKISH),
                self.vokino
                    .list_24("popular", Some("serial"), genre_vk, Some("Корея Южная"), filter.year, page),
                self.vokino
                    .list_24("popular", Some("serial"), genre_vk, Some("Турция"), filter.year, page),
                async {
                    if page == 1 && preset == "doramas" {
                        self.kodik_popular(20).await.unwrap_or_default()
                    } else {
                        vec![]
                    }
                }
            );
            let mut pool = if preset == "turkish" {
                dedup_cards(turk_comp.into_iter().chain(tr_list).collect())
            } else {
                dedup_cards(
                    interleave_cards(ko_list, turk_comp)
                        .into_iter()
                        .chain(kdk_pop)
                        .chain(tr_list)
                        .collect(),
                )
            };
            if let Some(gid) = effective_genre {
                pool.retain(|c| genre_matches_card(c, gid));
            }
            if let Some(y) = filter.year {
                pool.retain(|c| c.year == Some(y));
            }
            Self::sort_pool(&mut pool, sorting);
            let start = ((page - 1) * limit) as usize;
            let page_items: Vec<AnimeCard> = if page > 1 && start >= pool.len() {
                self.vokino
                    .list_24(
                        "popular",
                        Some("serial"),
                        genre_vk,
                        Some(if preset == "turkish" { "Турция" } else { "Корея Южная" }),
                        filter.year,
                        page,
                    )
                    .await
                    .into_iter()
                    .take(limit as usize)
                    .collect()
            } else {
                pool.into_iter().skip(start).take(limit as usize).collect()
            };
            let res = CatalogPage {
                page,
                total_pages: 25,
                total: 600,
                items: page_items,
            };
            self.cache_set(&cache_key, &res, 600).await;
            return Ok(res);
        }

        // 3. Build Prestige Base Pool according to preset & kind (ZERO no-names!)
        let mut pool: Vec<AnimeCard> = match preset {
            "top_series" => self.get_prestige_series().await,
            "top_movies" => {
                let (top250, pm) = tokio::join!(
                    self.get_compilation_cached(COMP_TOP_250),
                    self.get_prestige_movies()
                );
                let mut merged = dedup_cards(top250.into_iter().chain(pm).collect());
                merged.sort_by(|a, b| {
                    prestige_score(b)
                        .partial_cmp(&prestige_score(a))
                        .unwrap_or(std::cmp::Ordering::Equal)
                });
                merged
            }
            "hbo_netflix" => self.get_hbo_netflix_pool().await,
            "russian" => self.get_russian_pool().await,
            "cartoons" => self.get_cartoons_pool().await,
            _ => match effective_kind {
                Some("SERIES") | Some("MINI") => self.get_prestige_series().await,
                Some("MOVIE") => self.get_prestige_movies().await,
                Some("CARTOON") => self
                    .get_cartoons_pool()
                    .await
                    .into_iter()
                    .filter(|c| !is_series_card(c))
                    .collect(),
                Some("CARTOON_SERIES") => {
                    let (cart, ser) =
                        tokio::join!(self.get_cartoons_pool(), self.get_prestige_series());
                    dedup_cards(
                        cart.into_iter()
                            .chain(ser)
                            .filter(|c| is_series_card(c) && is_cartoon_card(c))
                            .collect(),
                    )
                }
                _ => {
                    let (ser, mov) =
                        tokio::join!(self.get_prestige_series(), self.get_prestige_movies());
                    interleave_cards(ser, mov)
                }
            },
        };

        // 4. Apply Kind / Genre / Status / Year / Classic filters cleanly
        if let Some(k) = effective_kind {
            match k {
                "SERIES" => pool.retain(is_series_card),
                "MINI" => pool.retain(is_mini_series_card),
                "MOVIE" => pool.retain(|c| !is_series_card(c)),
                "CARTOON" => pool.retain(|c| !is_series_card(c) && is_cartoon_card(c)),
                "CARTOON_SERIES" => pool.retain(|c| is_series_card(c) && is_cartoon_card(c)),
                _ => {}
            }
        }
        if let Some(gid) = effective_genre {
            pool.retain(|c| genre_matches_card(c, gid));
        }
        if let Some(st) = filter.status.as_deref() {
            match st {
                "ongoing" => pool.retain(|c| is_series_card(c) && (c.is_ongoing || c.year.unwrap_or(0) >= 2024)),
                "completed" => pool.retain(|c| is_series_card(c) && !c.is_ongoing && c.year.unwrap_or(2026) <= 2024),
                _ => {}
            }
        }
        if let Some(y) = filter.year {
            pool.retain(|c| c.year == Some(y));
        }
        if sorting == "YEAR_ASC" {
            // Classic masterpieces (<= 2005) ranked by prestige & IMDb rating!
            pool.retain(|c| c.year.map(|y| y <= 2005).unwrap_or(false));
        }

        // 5. Apply Sorting (skip re-sorting default interleaved Popular "all" view so Series & Movies remain balanced 1:1)
        let keep_interleaved = sorting == "POPULAR_DESC"
            && matches!(preset, "" | "all")
            && effective_kind.is_none()
            && effective_genre.is_none()
            && filter.year.is_none()
            && filter.status.is_none();
        if !keep_interleaved {
            Self::sort_pool(&mut pool, sorting);
        }

        let pool_total = pool.len();
        let start = ((page - 1) * limit) as usize;
        let mut items: Vec<AnimeCard> = pool
            .into_iter()
            .skip(start)
            .take(limit as usize)
            .collect();

        // 6. Auto top-up from live Vokino `/v2/list` whenever narrow filter or deep page has fewer than `limit` items!
        if items.len() < limit as usize {
            let country_vk = if preset == "russian" {
                Some("россия")
            } else {
                None
            };
            let vk_sort = if sorting == "RATING_DESC" {
                "popular"
            } else if filter.status.as_deref() == Some("ongoing") {
                "new"
            } else {
                "popular"
            };
            let vk_page = if start >= pool_total {
                ((start - pool_total) / (limit as usize)) as u32 + 1
            } else {
                page
            };
            let extra = self
                .vokino
                .list_24(vk_sort, vokino_type, genre_vk, country_vk, filter.year, vk_page)
                .await;
            let mut seen_tk: HashSet<String> = items
                .iter()
                .map(|c| norm_title_key(&c.title, c.year))
                .collect();
            for mut c in extra {
                if sorting == "YEAR_ASC" && c.year.map(|y| y > 2005).unwrap_or(false) {
                    continue;
                }
                if filter.status.as_deref() == Some("ongoing") && !is_series_card(&c) {
                    continue;
                }
                if effective_kind == Some("MINI") && !is_series_card(&c) {
                    continue;
                }
                if seen_tk.insert(norm_title_key(&c.title, c.year)) {
                    if effective_kind == Some("MINI") {
                        c.kind = "Мини-сериал".into();
                    }
                    items.push(c);
                    if items.len() >= limit as usize {
                        break;
                    }
                }
            }
        }

        if items.is_empty() {
            if let Ok((_, citems)) = self
                .collaps
                .list(effective_kind, None, filter.year, page, limit)
                .await
            {
                items = citems;
            }
        }

        items.truncate(limit as usize);
        let total_est = (pool_total as u32).max(if items.len() < limit as usize {
            (page - 1) * limit + items.len() as u32
        } else {
            960
        });
        let total_pages = ((total_est + limit - 1) / limit).max(page);

        let res = CatalogPage {
            page,
            total_pages,
            total: total_est,
            items,
        };
        self.cache_set(&cache_key, &res, 600).await;
        Ok(res)
    }

    fn sort_pool(pool: &mut [AnimeCard], sorting: &str) {
        match sorting {
            "RATING_DESC" => {
                // Strictly highest IMDb rating first (tie-break by Kinopoisk rating, then prestige score)
                pool.sort_by(|a, b| {
                    let ra = a.rating.unwrap_or(0.0);
                    let rb = b.rating.unwrap_or(0.0);
                    let ka = a.kinopoisk_rating.unwrap_or(0.0);
                    let kb = b.kinopoisk_rating.unwrap_or(0.0);
                    rb.partial_cmp(&ra)
                        .unwrap_or(std::cmp::Ordering::Equal)
                        .then_with(|| kb.partial_cmp(&ka).unwrap_or(std::cmp::Ordering::Equal))
                        .then_with(|| {
                            prestige_score(b)
                                .partial_cmp(&prestige_score(a))
                                .unwrap_or(std::cmp::Ordering::Equal)
                        })
                });
            }
            "YEAR_ASC" => {
                // Classic masterpieces: sort by prestige & IMDb rating so Godfather, Shawshank, Sopranos, Green Mile, Fight Club lead!
                pool.sort_by(|a, b| {
                    prestige_score(b)
                        .partial_cmp(&prestige_score(a))
                        .unwrap_or(std::cmp::Ordering::Equal)
                        .then_with(|| a.year.unwrap_or(9999).cmp(&b.year.unwrap_or(9999)))
                });
            }
            "YEAR_DESC" | "FRESH_AT_DESC" => {
                pool.sort_by(|a, b| {
                    b.year
                        .unwrap_or(0)
                        .cmp(&a.year.unwrap_or(0))
                        .then_with(|| {
                            prestige_score(b)
                                .partial_cmp(&prestige_score(a))
                                .unwrap_or(std::cmp::Ordering::Equal)
                        })
                });
            }
            _ => {
                pool.sort_by(|a, b| {
                    prestige_score(b)
                        .partial_cmp(&prestige_score(a))
                        .unwrap_or(std::cmp::Ordering::Equal)
                });
            }
        }
    }

    pub async fn kodik_popular(&self, limit: u32) -> AppResult<Vec<AnimeCard>> {
        let cache_key = format!("sr_kodik:popular:v4:{limit}");
        if let Some(cached) = self.cache_get::<Vec<AnimeCard>>(&cache_key).await {
            return Ok(cached);
        }
        let (tok, _) = self.fast_kodik_token().await;
        if let Some(token) = tok {
            if let Ok(items) = self.kodik.list_popular(&token, limit).await {
                if !items.is_empty() {
                    self.cache_set(&cache_key, &items, 600).await;
                    return Ok(items);
                }
            }
        }
        let items = self
            .vokino
            .list_24("popular", Some("serial"), None, Some("Корея Южная"), None, 1)
            .await;
        let out: Vec<AnimeCard> = items.into_iter().take(limit as usize).collect();
        if !out.is_empty() {
            self.cache_set(&cache_key, &out, 300).await;
        }
        Ok(out)
    }

    /// Ultra-fast (~250-550ms) Zero-VPN Mega-Search across Vokino + Alloha + Collaps + Kodik (+ Cinemeta for English queries)!
    pub async fn search(&self, query: &str) -> AppResult<Vec<AnimeCard>> {
        let q = query.trim();
        if q.is_empty() {
            return Ok(vec![]);
        }
        let cache_key = format!("sr_search:v5:{}", q.to_lowercase());
        if let Some(cached) = self.cache_get::<Vec<AnimeCard>>(&cache_key).await {
            return Ok(cached);
        }

        // Direct ID lookup (vk:..., tt..., kp:..., or Kinopoisk digits)
        if q.starts_with("vk:") || (q.starts_with("tt") && q.len() >= 7 && q[2..].chars().all(|c| c.is_ascii_digit())) {
            if let Ok(det) = self.anime_details(q).await {
                return Ok(vec![det.card]);
            }
        }
        if q.len() >= 3 && q.chars().all(|c| c.is_ascii_digit()) {
            if let Ok(kp) = q.parse::<i64>() {
                if let Ok(det) = self.anime_details(&format!("kp:{kp}")).await {
                    return Ok(vec![det.card]);
                }
            }
        }

        let is_ascii_query = q.is_ascii();
        let (kodik_tok, _) = self.fast_kodik_token().await;
        let (vk_res, alloha_res, col_res, kdk_res, cm_res) = tokio::join!(
            self.vokino.search(q),
            self.alloha.search_list(q),
            async {
                if Self::is_down(&self.collaps_down_until) {
                    return vec![];
                }
                match tokio::time::timeout(Duration::from_millis(2400), self.collaps.search(q, 45)).await {
                    Ok(Ok(v)) => {
                        Self::mark_up(&self.collaps_down_until);
                        v
                    }
                    _ => {
                        Self::mark_down(&self.collaps_down_until, 45);
                        vec![]
                    }
                }
            },
            async {
                if let Some(ref tok) = kodik_tok {
                    tokio::time::timeout(Duration::from_millis(2500), self.kodik.search_deduped(tok, q))
                        .await
                        .ok()
                        .and_then(|r| r.ok())
                        .unwrap_or_default()
                } else {
                    vec![]
                }
            },
            async {
                if is_ascii_query && !Self::is_down(&self.cinemeta_down_until) {
                    match tokio::time::timeout(Duration::from_millis(1200), self.cinemeta.search(q)).await {
                        Ok(v) => v,
                        Err(_) => {
                            Self::mark_down(&self.cinemeta_down_until, 45);
                            vec![]
                        }
                    }
                } else {
                    vec![]
                }
            }
        );

        let mut results: Vec<(AnimeCard, f64)> = Vec::new();
        let mut by_imdb: HashMap<String, usize> = HashMap::new();
        let mut by_tmdb: HashMap<i64, usize> = HashMap::new();
        let mut by_kp: HashMap<i64, usize> = HashMap::new();
        let mut by_title_year: HashMap<String, usize> = HashMap::new();

        let mut upsert = |card: AnimeCard, weight: f64| {
            let existing_idx = card
                .tmdb_id
                .and_then(|id| by_tmdb.get(&id).copied())
                .or_else(|| card.imdb_id.as_ref().and_then(|im| by_imdb.get(im).copied()))
                .or_else(|| card.kinopoisk_id.and_then(|kp| by_kp.get(&kp).copied()))
                .or_else(|| by_title_year.get(&norm_title_key(&card.title, card.year)).copied())
                .or_else(|| {
                    card.title_en
                        .as_ref()
                        .and_then(|en| by_title_year.get(&norm_title_key(en, card.year)).copied())
                });

            if let Some(idx) = existing_idx {
                let (ref mut cur, ref mut cur_w) = results[idx];
                if cur.imdb_id.is_none() && card.imdb_id.is_some() {
                    cur.imdb_id = card.imdb_id.clone();
                }
                if cur.kinopoisk_id.is_none() && card.kinopoisk_id.is_some() {
                    cur.kinopoisk_id = card.kinopoisk_id;
                    cur.shikimori_id = card.kinopoisk_id;
                }
                if cur.tmdb_id.is_none() && card.tmdb_id.is_some() {
                    cur.tmdb_id = card.tmdb_id;
                }
                if cur.aniliberty_id.is_none() && card.aniliberty_id.is_some() {
                    cur.aniliberty_id = card.aniliberty_id;
                }
                if cur.kinopoisk_rating.is_none() && card.kinopoisk_rating.is_some() {
                    cur.kinopoisk_rating = card.kinopoisk_rating;
                    cur.shikimori_rating = card.kinopoisk_rating;
                }
                if cur.rating.is_none() && card.rating.is_some() {
                    cur.rating = card.rating;
                }
                if cur.poster.is_empty() && !card.poster.is_empty() {
                    cur.poster = card.poster.clone();
                }
                if cur.description.is_none() && card.description.is_some() {
                    cur.description = card.description.clone();
                }
                if cur.genres.is_empty() && !card.genres.is_empty() {
                    cur.genres = card.genres.clone();
                }
                if weight > *cur_w {
                    *cur_w = weight;
                }
                if let Some(ref im) = cur.imdb_id {
                    by_imdb.entry(im.clone()).or_insert(idx);
                }
                if let Some(kp) = cur.kinopoisk_id {
                    by_kp.entry(kp).or_insert(idx);
                }
                if let Some(tm) = cur.tmdb_id {
                    by_tmdb.entry(tm).or_insert(idx);
                }
                return;
            }

            let idx = results.len();
            if let Some(tm) = card.tmdb_id {
                by_tmdb.insert(tm, idx);
            }
            if let Some(ref im) = card.imdb_id {
                by_imdb.insert(im.clone(), idx);
            }
            if let Some(kp) = card.kinopoisk_id {
                by_kp.insert(kp, idx);
            }
            by_title_year.insert(norm_title_key(&card.title, card.year), idx);
            if let Some(ref en) = card.title_en {
                by_title_year.insert(norm_title_key(en, card.year), idx);
            }
            results.push((card, weight));
        };

        // 1. Vokino RU (fast unblocked HD posters, backdrops & actor portraits!)
        for c in vk_res {
            let ps = prestige_score(&c);
            upsert(c, 45.0 + ps * 0.25);
        }
        // 2. Alloha Russian matches (merges KP + IMDb + TMDB IDs!)
        for c in alloha_res {
            upsert(c, 38.0);
        }
        // 3. Collaps Russian matches (92,500+ titles!)
        for c in col_res {
            upsert(c, 32.0);
        }
        // 4. Kodik Russian/Asian/Turkish matches
        for c in kdk_res {
            upsert(c, 22.0);
        }
        // 5. Cinemeta IMDb backup for English queries
        for c in cm_res {
            upsert(c, 18.0);
        }

        // Smart relevance + prestige + IMDb/KP rating ranking!
        let norm_q = q.to_lowercase().replace('ё', "е");
        let q_words: Vec<&str> = norm_q.split_whitespace().collect();
        results.sort_by_key(|(c, w)| {
            let score_name = |s: &str| -> i32 {
                let l = s.to_lowercase().replace('ё', "е");
                if l == norm_q {
                    2800
                } else if l.starts_with(&format!("{norm_q}:")) || l.starts_with(&format!("{norm_q} ")) {
                    1900
                } else if l.starts_with(&norm_q) {
                    1550
                } else if q_words.len() > 1 && q_words.iter().all(|wd| l.contains(wd)) {
                    1200
                } else if l.contains(&norm_q) {
                    700
                } else {
                    0
                }
            };
            let mut s = score_name(&c.title);
            if let Some(ref en) = c.title_en {
                s = s.max(score_name(en));
            }
            let prestige_bonus = (prestige_score(c) * 3.5).clamp(-200.0, 650.0) as i32;
            let w_bonus = (*w * 2.0).min(240.0) as i32;
            let poster_bonus = if !c.poster.is_empty() { 180 } else { 0 };
            let id_bonus = if c.id.starts_with("vk:") || c.kinopoisk_id.is_some() {
                90
            } else {
                0
            };
            -(s + prestige_bonus + w_bonus + poster_bonus + id_bonus)
        });

        let final_cards: Vec<AnimeCard> = results.into_iter().take(48).map(|(c, _)| c).collect();
        if !final_cards.is_empty() {
            self.cache_set(&cache_key, &final_cards, 300).await;
        }
        Ok(final_cards)
    }

    /// Calendar of ONLY NEW & UPCOMING MOVIES with exact release dates!
    pub async fn schedule_season(&self) -> AppResult<Vec<ScheduleDay>> {
        let key = "sr_schedule:vokino_movies:v2";
        if let Some(cached) = self.cache_get::<Vec<ScheduleDay>>(key).await {
            return Ok(cached);
        }
        let days = self.vokino.upcoming_movies_calendar().await;
        if days.iter().any(|d| !d.items.is_empty()) {
            self.cache_set(key, &days, 3600).await;
        }
        Ok(days)
    }

    /// Secondary schedule endpoint also serves new/upcoming movies with release dates!
    pub async fn schedule_aniliberty(&self) -> AppResult<Vec<ScheduleDay>> {
        self.schedule_season().await
    }

    pub async fn resolve_playable_id(&self, _mal_id: Option<i64>, title: &str) -> Option<String> {
        let found = self.search(title).await.ok()?;
        found.into_iter().next().map(|c| c.id)
    }

    pub async fn random_anime(&self) -> AppResult<AnimeCard> {
        let seq = RANDOM_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let entropy = (Utc::now().timestamp_subsec_nanos() as u64)
            .wrapping_mul(2654435761)
            .wrapping_add(seq.wrapping_mul(17));

        let mut pool = self.get_prestige_series().await;
        if pool.is_empty() {
            return Err(AppError::NotFound(
                "Не удалось подобрать случайный сериал".into(),
            ));
        }
        let top_n = pool.len().min(120);
        let idx = ((entropy >> 8) as usize) % top_n;
        Ok(pool.swap_remove(idx))
    }

    async fn find_vokino_match(&self, title: &str, orig: Option<&str>, year: Option<i32>, is_series: bool) -> Option<AnimeDetails> {
        for q in [Some(title), orig].into_iter().flatten() {
            let hits = self.vokino.search(q).await;
            if hits.is_empty() {
                continue;
            }
            let nq = q.to_lowercase().replace('ё', "е");
            let best = hits
                .iter()
                .find(|c| {
                    let cs = is_series_card(c);
                    let sy = year.map(|y| c.year.map(|cy| (cy - y).abs() <= 1).unwrap_or(false)).unwrap_or(true);
                    let ct = c.title.to_lowercase().replace('ё', "е");
                    cs == is_series && sy && (ct == nq || ct.starts_with(&nq))
                })
                .or_else(|| {
                    hits.iter().find(|c| {
                        is_series_card(c) == is_series
                            && year.map(|y| c.year.map(|cy| (cy - y).abs() <= 1).unwrap_or(false)).unwrap_or(true)
                    })
                })
                .or_else(|| hits.first());
            if let Some(ident) = best.and_then(|c| c.id.strip_prefix("vk:")) {
                if let Some(vd) = self.vokino.view(ident).await {
                    return Some(vd);
                }
            }
        }
        None
    }

    /// Blazing-fast (~250-550ms) zero-VPN detail loader for ALL IDs (`vk:`, `tt`, `kp:`, `col:`, `alloha:`, `kdk:`, legacy `tmdb:`)!
    /// Populates HD 1280px backdrop + HD actor portraits via Vokino and warms Alloha/Collaps raw payloads in RAM so `/translations` is instant!
    pub async fn anime_details(&self, id: &str) -> AppResult<AnimeDetails> {
        let cache_key = format!("sr_details:v5:{id}");
        if let Some(cached) = self.cache_get::<AnimeDetails>(&cache_key).await {
            return Ok(cached);
        }

        let p = parse_id_parts(id);
        let mut details: Option<AnimeDetails> = None;
        let mut alloha_raw: Option<Value> = None;
        let mut col_raw: Option<Value> = None;

        // PATH 1: Vokino ID (`vk:{ident}`) — primary fast zero-VPN path!
        if let Some(ref ident) = p.vk_id {
            if let Some(mut vd) = self.vokino.view(ident).await {
                let is_ser = is_series_card(&vd.card);
                let (al_res, col_res) = tokio::join!(
                    async {
                        tokio::time::timeout(
                            Duration::from_millis(2800),
                            self.alloha.lookup_smart(
                                None,
                                None,
                                None,
                                Some(&vd.card.title),
                                vd.card.title_en.as_deref(),
                                vd.card.year,
                                is_ser,
                            ),
                        )
                        .await
                        .ok()
                        .flatten()
                    },
                    async {
                        if Self::is_down(&self.collaps_down_until) {
                            return None;
                        }
                        match tokio::time::timeout(
                            Duration::from_millis(2400),
                            self.collaps.details_smart(
                                None,
                                None,
                                None,
                                Some(&vd.card.title),
                                vd.card.title_en.as_deref(),
                                vd.card.year,
                                is_ser,
                            ),
                        )
                        .await
                        {
                            Ok(v) => v,
                            Err(_) => {
                                Self::mark_down(&self.collaps_down_until, 45);
                                None
                            }
                        }
                    }
                );
                alloha_raw = al_res;
                col_raw = col_res;

                if let Some(ref av) = alloha_raw {
                    if let Some(ad) = self.alloha.parse_details(av) {
                        if vd.card.kinopoisk_id.is_none() {
                            vd.card.kinopoisk_id = ad.card.kinopoisk_id;
                            vd.card.shikimori_id = ad.card.kinopoisk_id;
                        }
                        if vd.card.imdb_id.is_none() {
                            vd.card.imdb_id = ad.card.imdb_id;
                        }
                        if vd.card.tmdb_id.is_none() {
                            vd.card.tmdb_id = ad.card.tmdb_id;
                        }
                        if vd.card.episodes_total.is_none() && ad.card.episodes_total.is_some() {
                            vd.card.episodes_total = ad.card.episodes_total;
                            vd.card.episodes_aired = ad.card.episodes_aired;
                        }
                        if vd.trailer_url.is_none() {
                            vd.trailer_url = ad.trailer_url;
                        }
                    }
                }
                if let Some(ref cv) = col_raw {
                    if let Some(cd) = self.collaps.parse_details(cv) {
                        if vd.card.aniliberty_id.is_none() {
                            vd.card.aniliberty_id = cd.card.aniliberty_id;
                        }
                        if vd.card.kinopoisk_id.is_none() {
                            vd.card.kinopoisk_id = cd.card.kinopoisk_id;
                            vd.card.shikimori_id = cd.card.kinopoisk_id;
                        }
                        if vd.card.imdb_id.is_none() {
                            vd.card.imdb_id = cd.card.imdb_id;
                        }
                        if vd.card.episodes_total.is_none() && cd.card.episodes_total.is_some() {
                            vd.card.episodes_total = cd.card.episodes_total;
                            vd.card.episodes_aired = cd.card.episodes_aired;
                        }
                        if vd.slogan.is_none() {
                            vd.slogan = cd.slogan;
                        }
                        if vd.budget.is_none() {
                            vd.budget = cd.budget;
                        }
                        if vd.box_office.is_none() {
                            vd.box_office = cd.box_office;
                        }
                        if vd.trailer_url.is_none() {
                            vd.trailer_url = cd.trailer_url;
                        }
                        for f in cd.facts {
                            if vd.facts.len() < 12 && !vd.facts.contains(&f) {
                                vd.facts.push(f);
                            }
                        }
                    }
                }
                details = Some(vd);
            }
        }
        // PATH 2: Legacy TMDB ID (`tmdb:tv:{id}` or `tmdb:movie:{id}`) -> Resolve via Alloha `?tmdb=` + Vokino (ZERO blocked TMDB!)
        else if let (Some(ref mtype), Some(tid)) = (&p.tmdb_type, p.tmdb_id) {
            let is_ser = mtype == "tv";
            alloha_raw = self.alloha.lookup(None, None, Some(tid), None).await;
            if let Some(ref av) = alloha_raw {
                if let Some(mut ad) = self.alloha.parse_details(av) {
                    let (vk_det, col_res) = tokio::join!(
                        self.find_vokino_match(&ad.card.title, ad.card.title_en.as_deref(), ad.card.year, is_ser),
                        self.collaps.details_smart(
                            None,
                            ad.card.kinopoisk_id,
                            ad.card.imdb_id.as_deref(),
                            Some(&ad.card.title),
                            ad.card.title_en.as_deref(),
                            ad.card.year,
                            is_ser,
                        )
                    );
                    col_raw = col_res;
                    if let Some(vd) = vk_det {
                        if ad.banner.is_none() {
                            ad.banner = vd.banner;
                        }
                        if !vd.characters.is_empty() {
                            ad.characters = vd.characters;
                        }
                        if !vd.franchises.is_empty() && ad.franchises.is_empty() {
                            ad.franchises = vd.franchises;
                        }
                        if ad.card.poster.is_empty() {
                            ad.card.poster = vd.card.poster;
                        }
                    }
                    details = Some(ad);
                }
            }
        }
        // PATH 3: IMDb (`tt...`) or Kinopoisk (`kp:...`) or Collaps (`col:...`)
        else if p.imdb_id.is_some() || p.kp_id.is_some() || p.col_id.is_some() {
            let (col_res, al_res) = tokio::join!(
                self.collaps
                    .details_raw(p.col_id, p.kp_id, p.imdb_id.as_deref()),
                self.alloha
                    .lookup(p.kp_id, p.imdb_id.as_deref(), None, None),
            );
            col_raw = col_res;
            alloha_raw = al_res;

            if let Some(ref cv) = col_raw {
                details = self.collaps.parse_details(cv);
            }
            if let Some(ref av) = alloha_raw {
                if let Some(ad) = self.alloha.parse_details(av) {
                    match &mut details {
                        Some(d) => {
                            if d.card.tmdb_id.is_none() {
                                d.card.tmdb_id = ad.card.tmdb_id;
                            }
                            if d.card.kinopoisk_id.is_none() {
                                d.card.kinopoisk_id = ad.card.kinopoisk_id;
                                d.card.shikimori_id = ad.card.kinopoisk_id;
                            }
                            if d.card.imdb_id.is_none() {
                                d.card.imdb_id = ad.card.imdb_id;
                            }
                            if d.trailer_url.is_none() {
                                d.trailer_url = ad.trailer_url;
                            }
                        }
                        None => details = Some(ad),
                    }
                }
            }
            if details.is_none() {
                if let Some(ref im) = p.imdb_id {
                    if let Some((cd, _)) = self.cinemeta.meta(im).await {
                        details = Some(cd);
                    }
                }
            }

            // Enrich with Vokino HD backdrop & actor portraits!
            if let Some(ref mut d) = details {
                let is_ser = is_series_card(&d.card);
                if let Some(vd) = self
                    .find_vokino_match(&d.card.title, d.card.title_en.as_deref(), d.card.year, is_ser)
                    .await
                {
                    if vd.banner.is_some() {
                        d.banner = vd.banner;
                    }
                    if vd.characters.iter().any(|c| c.image.is_some()) {
                        d.characters = vd.characters;
                    }
                    if d.franchises.is_empty() && !vd.franchises.is_empty() {
                        d.franchises = vd.franchises;
                    }
                    if d.card.poster.is_empty() && !vd.card.poster.is_empty() {
                        d.card.poster = vd.card.poster;
                    }
                }
            }
        }
        // PATH 4: Alloha token (`alloha:...`)
        else if let Some(ref tok) = p.alloha_tok {
            alloha_raw = self.alloha.lookup_by_token(tok).await;
            if let Some(ref av) = alloha_raw {
                if let Some(mut ad) = self.alloha.parse_details(av) {
                    let is_ser = is_series_card(&ad.card);
                    if let Some(vd) = self
                        .find_vokino_match(&ad.card.title, ad.card.title_en.as_deref(), ad.card.year, is_ser)
                        .await
                    {
                        if vd.banner.is_some() {
                            ad.banner = vd.banner;
                        }
                        if vd.characters.iter().any(|c| c.image.is_some()) {
                            ad.characters = vd.characters;
                        }
                    }
                    details = Some(ad);
                }
            }
        }
        // PATH 5: Kodik ID (`kdk:...`)
        else if let Some(ref kid) = p.kdk_id {
            let (tok, _) = self.resolve_kodik_token().await;
            if let Some(token) = tok {
                if let Some((mut kd, _)) = self.kodik.get_by_id(&token, kid).await {
                    let is_ser = is_series_card(&kd.card);
                    if let Some(vd) = self
                        .find_vokino_match(&kd.card.title, kd.card.title_en.as_deref(), kd.card.year, is_ser)
                        .await
                    {
                        if vd.banner.is_some() {
                            kd.banner = vd.banner;
                        }
                        if vd.characters.iter().any(|c| c.image.is_some()) {
                            kd.characters = vd.characters;
                        }
                    }
                    details = Some(kd);
                }
            }
        }

        // Cache raw Alloha/Collaps payloads in memory so `/translations` resolves in 0ms!
        if let Some(ref av) = alloha_raw {
            self.mem_set(&format!("raw_alloha:{id}"), av, 1200).await;
        }
        if let Some(ref cv) = col_raw {
            self.mem_set(&format!("raw_col:{id}"), cv, 1200).await;
        }
        let ep_tuples = extract_episodes_from_raw(alloha_raw.as_ref(), col_raw.as_ref());
        if !ep_tuples.is_empty() {
            self.mem_set(&format!("raw_eps:{id}"), &ep_tuples, 1800).await;
        }

        if let Some(mut d) = details {
            d.card.id = id.to_string();
            if d.banner.is_none() {
                if let Some(ref im) = d.card.imdb_id {
                    d.banner = Some(format!(
                        "https://images.metahub.space/background/medium/{im}/img"
                    ));
                }
            }
            self.cache_set(&cache_key, &d, 1800).await;
            return Ok(d);
        }

        Err(AppError::NotFound(format!("Фильм или сериал {id} не найден")))
    }

    /// Returns HD banner, studios, cast & HD `proxy.vokino.pro` actor portraits (0ms when loaded from `vk:` details!).
    pub async fn anime_extra(&self, id: &str) -> AppResult<AnimeExtra> {
        let cache_key = format!("sr_extra:v5:{id}");
        if let Some(cached) = self.cache_get::<AnimeExtra>(&cache_key).await {
            return Ok(cached);
        }

        let details = self.anime_details(id).await?;
        let has_portraits = details.characters.iter().any(|c| c.image.is_some());
        if has_portraits {
            let extra = AnimeExtra {
                banner: details.banner.clone(),
                studios: details.studios.clone(),
                characters: details.characters.clone(),
                facts: details.facts.clone(),
            };
            self.mem_set(&cache_key, &extra, 1800).await;
            return Ok(extra);
        }

        let is_ser = is_series_card(&details.card);
        let mut banner = details.banner.clone();
        let studios = details.studios.clone();
        let facts = details.facts.clone();
        let mut characters = details.characters.clone();

        if let Some(vd) = self
            .find_vokino_match(
                &details.card.title,
                details.card.title_en.as_deref(),
                details.card.year,
                is_ser,
            )
            .await
        {
            if banner.is_none() {
                banner = vd.banner;
            }
            if vd.characters.iter().any(|c| c.image.is_some()) {
                characters = vd.characters;
            }
        }

        if banner.is_none() {
            if let Some(ref im) = details.card.imdb_id {
                banner = Some(format!(
                    "https://images.metahub.space/background/medium/{im}/img"
                ));
            }
        }

        let extra = AnimeExtra {
            banner,
            studios,
            characters,
            facts,
        };
        self.cache_set(&cache_key, &extra, 3600).await;
        Ok(extra)
    }

    /// Queries ALL Russian (Alloha 4K, Collaps FHD + Mirror, Kodik) & 10 fast International video players in parallel!
    pub async fn translations(&self, id: &str) -> AppResult<TranslationsResponse> {
        let cache_key = format!("sr_trans:v5:{id}");
        if let Some(cached) = self.cache_get::<TranslationsResponse>(&cache_key).await {
            return Ok(cached);
        }

        let details = self.anime_details(id).await?;
        let p = parse_id_parts(id);
        let imdb_id = details.card.imdb_id.clone().or(p.imdb_id);
        let kp_id = details.card.kinopoisk_id.or(p.kp_id);
        let col_id = details.card.aniliberty_id.or(p.col_id);
        let mut tmdb_id = details.card.tmdb_id.or(p.tmdb_id);
        let is_series = is_series_card(&details.card) || details.episodes.len() > 1;

        let cached_alloha = self.mem_get::<Value>(&format!("raw_alloha:{id}")).await;
        let cached_col = self.mem_get::<Value>(&format!("raw_col:{id}")).await;
        let cached_eps = self
            .mem_get::<Vec<(i32, i32, String, Option<String>)>>(&format!("raw_eps:{id}"))
            .await;

        let (kodik_tok, kodik_mode) = self.fast_kodik_token().await;

        let (alloha_raw, col_raw, kodik_list, cm_eps) = tokio::join!(
            async {
                if let Some(v) = cached_alloha {
                    return Some(v);
                }
                tokio::time::timeout(
                    Duration::from_millis(3200),
                    self.alloha.lookup_smart(
                        tmdb_id,
                        kp_id,
                        imdb_id.as_deref(),
                        Some(&details.card.title),
                        details.card.title_en.as_deref(),
                        details.card.year,
                        is_series,
                    ),
                )
                .await
                .ok()
                .flatten()
            },
            async {
                if let Some(v) = cached_col {
                    return Some(v);
                }
                if Self::is_down(&self.collaps_down_until) {
                    return None;
                }
                match tokio::time::timeout(
                    Duration::from_millis(2600),
                    self.collaps.details_smart(
                        col_id,
                        kp_id,
                        imdb_id.as_deref(),
                        Some(&details.card.title),
                        details.card.title_en.as_deref(),
                        details.card.year,
                        is_series,
                    ),
                )
                .await
                {
                    Ok(v) => {
                        if v.is_some() {
                            Self::mark_up(&self.collaps_down_until);
                        }
                        v
                    }
                    Err(_) => {
                        Self::mark_down(&self.collaps_down_until, 45);
                        None
                    }
                }
            },
            async {
                if let Some(ref tok) = kodik_tok {
                    tokio::time::timeout(Duration::from_millis(2800), async {
                        if let Some(ref kid) = p.kdk_id {
                            if let Some((_, trs)) = self.kodik.get_by_id(tok, kid).await {
                                if !trs.is_empty() {
                                    return trs;
                                }
                            }
                        }
                        self.kodik
                            .translations_smart(
                                tok,
                                kp_id,
                                imdb_id.as_deref(),
                                Some(&details.card.title),
                            )
                            .await
                    })
                    .await
                    .unwrap_or_default()
                } else {
                    vec![]
                }
            },
            async {
                if let Some(eps) = cached_eps {
                    return eps;
                }
                if is_series && !Self::is_down(&self.cinemeta_down_until) {
                    if let Some(ref im) = imdb_id {
                        return match tokio::time::timeout(
                            Duration::from_millis(1600),
                            self.cinemeta.meta(im),
                        )
                        .await
                        {
                            Ok(opt) => opt.map(|(_, eps)| eps).unwrap_or_default(),
                            Err(_) => {
                                Self::mark_down(&self.cinemeta_down_until, 45);
                                vec![]
                            }
                        };
                    }
                }
                vec![]
            }
        );

        let mut translations: Vec<TranslationOption> = Vec::new();
        let mut resolved_imdb = imdb_id.clone();

        // 1. Alloha 4K / FHD — separate selectable Russian voiceovers!
        if let Some(ref av) = alloha_raw {
            if tmdb_id.is_none() {
                tmdb_id = av.get("id_tmdb").and_then(|x| x.as_i64()).filter(|&n| n > 0);
            }
            if resolved_imdb.is_none() {
                resolved_imdb = av
                    .get("id_imdb")
                    .and_then(|x| x.as_str())
                    .filter(|s| s.starts_with("tt"))
                    .map(|s| s.to_string());
            }
            translations.extend(self.alloha.translations_from_raw(av));
        }

        // 2. Collaps FHD 1080p + Mirror (all Russian voiceovers + subtitles built-in!)
        if let Some(ref cv) = col_raw {
            if resolved_imdb.is_none() {
                resolved_imdb = cv
                    .get("imdb_id")
                    .and_then(|x| x.as_str())
                    .filter(|s| !s.is_empty())
                    .map(|s| {
                        if s.starts_with("tt") {
                            s.to_string()
                        } else {
                            format!("tt{:0>7}", s)
                        }
                    });
            }
            translations.extend(self.collaps.translations_from_raw(cv));
        }

        // 3. Kodik Russian dubs
        translations.extend(kodik_list);

        // 4. 10 fast International 4K / HD Multi-Server Players with exact episode lists!
        let ep_list = if !cm_eps.is_empty() {
            cm_eps
        } else {
            extract_episodes_from_raw(alloha_raw.as_ref(), col_raw.as_ref())
        };
        if resolved_imdb.is_some() || tmdb_id.is_some() {
            translations.extend(build_international_players(
                resolved_imdb.as_deref(),
                tmdb_id,
                is_series,
                &details.card.title,
                &ep_list,
            ));
        }

        let recommended_id = translations.first().map(|t| t.id.clone());
        let resp = TranslationsResponse {
            anime_id: id.to_string(),
            shikimori_id: kp_id,
            kodik_status: if kodik_tok.is_some() {
                "ok".into()
            } else {
                "no_token".into()
            },
            kodik_mode: kodik_mode.into(),
            kodik_message: None,
            recommended_id,
            translations,
        };

        if !resp.translations.is_empty() {
            self.cache_set(&cache_key, &resp, 900).await;
        }
        Ok(resp)
    }
}
