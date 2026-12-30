use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::Duration;

use base64::Engine;
use serde::Deserialize;

use crate::error::{AppError, AppResult};
use crate::models::{AnimeCard, AnimeDetails, EpisodeInfo, TranslationOption};

const KODIK_BASE: &str = "https://kodik-api.com";
const PUBLIC_TOKENS_URLS: &[&str] = &[
    "https://cdn.jsdelivr.net/gh/YaNesyTortiK/AnimeParsers@main/kdk_tokns/tokens.json",
    "https://raw.githubusercontent.com/YaNesyTortiK/AnimeParsers/main/kdk_tokns/tokens.json",
];

#[derive(Clone)]
pub struct KodikClient {
    http: reqwest::Client,
}

#[derive(Debug, Deserialize)]
struct TokenEntry {
    tokn: String,
    #[serde(default)]
    functions_availability: HashMap<String, bool>,
}

#[derive(Debug, Deserialize)]
struct TokensFile {
    #[serde(default)]
    stable: Vec<TokenEntry>,
    #[serde(default)]
    unstable: Vec<TokenEntry>,
}

#[derive(Debug, Deserialize)]
struct KodikTranslation {
    id: i64,
    title: String,
    #[serde(rename = "type", default)]
    kind: String,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum KodikEpisodeVal {
    Link(String),
    Obj {
        link: String,
        #[serde(default)]
        title: Option<String>,
        #[serde(default)]
        screenshots: Vec<String>,
    },
}

#[derive(Debug, Deserialize)]
struct KodikSeason {
    #[serde(default)]
    episodes: BTreeMap<String, KodikEpisodeVal>,
}

#[derive(Debug, Deserialize)]
struct KodikMaterialData {
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    poster_url: Option<String>,
    #[serde(default)]
    anime_poster_url: Option<String>,
    #[serde(default)]
    anime_genres: Vec<String>,
    #[serde(default)]
    genres: Vec<String>,
    #[serde(default)]
    shikimori_rating: Option<f64>,
    #[serde(default)]
    anime_status: Option<String>,
    #[serde(default)]
    anime_kind: Option<String>,
    #[serde(default)]
    episodes_total: Option<i32>,
    #[serde(default)]
    episodes_aired: Option<i32>,
    #[serde(default)]
    duration: Option<i32>,
    #[serde(default)]
    anime_studios: Vec<String>,
    #[serde(default)]
    minimal_age: Option<i32>,
}

#[derive(Debug, Deserialize)]
struct KodikItem {
    id: String,
    #[serde(rename = "type", default)]
    media_type: String,
    link: String,
    title: String,
    #[serde(default)]
    title_orig: Option<String>,
    #[serde(default)]
    year: Option<i32>,
    #[serde(default)]
    episodes_count: Option<i32>,
    #[serde(default)]
    shikimori_id: Option<String>,
    #[serde(default)]
    quality: Option<String>,
    translation: KodikTranslation,
    #[serde(default)]
    seasons: BTreeMap<String, KodikSeason>,
    #[serde(default)]
    material_data: Option<KodikMaterialData>,
}

#[derive(Debug, Deserialize)]
struct KodikSearchResp {
    #[serde(default)]
    results: Vec<KodikItem>,
    #[serde(default)]
    error: Option<String>,
}

pub fn decrypt_public_token(encoded: &str) -> Option<String> {
    let mid = encoded.len() / 2;
    let first_rev: String = encoded[..mid].chars().rev().collect();
    let second_rev: String = encoded[mid..].chars().rev().collect();
    let engine = base64::engine::general_purpose::STANDARD;
    let p1 = engine.decode(first_rev.as_bytes()).ok()?;
    let p2 = engine.decode(second_rev.as_bytes()).ok()?;
    let s1 = String::from_utf8(p1).ok()?;
    let s2 = String::from_utf8(p2).ok()?;
    Some(format!("{s2}{s1}"))
}

fn normalize_embed_url(link: &str) -> String {
    if link.starts_with("//") {
        format!("https:{link}")
    } else if link.starts_with("http") {
        link.to_string()
    } else {
        format!("https://{link}")
    }
}

fn parse_kodik_episodes(item: &KodikItem) -> Vec<EpisodeInfo> {
    let mut eps = Vec::new();
    // Sort seasons numerically, skipping season "0" (specials) when main seasons exist
    let has_main_season = item.seasons.keys().any(|k| k != "0");
    let mut season_keys: Vec<(&String, i32)> = item
        .seasons
        .keys()
        .filter(|k| !has_main_season || k.as_str() != "0")
        .map(|k| (k, k.parse::<i32>().unwrap_or(1)))
        .collect();
    season_keys.sort_by_key(|(_, n)| *n);

    let multi_season = season_keys.len() > 1;
    let mut seen_nums = HashSet::new();

    for (sk, snum) in season_keys {
        if let Some(season) = item.seasons.get(sk) {
            let mut ep_entries: Vec<(&String, f64, &KodikEpisodeVal)> = season
                .episodes
                .iter()
                .map(|(k, v)| (k, k.parse::<f64>().unwrap_or(1.0), v))
                .collect();
            ep_entries.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));

            for (ep_key, num, val) in ep_entries {
                let display_num = if !seen_nums.insert(num.to_bits()) {
                    eps.len() as f64 + 1.0
                } else {
                    num
                };
                let prefix = if multi_season {
                    format!("С{snum} · ")
                } else {
                    String::new()
                };
                let (raw_link, ep_title, preview) = match val {
                    KodikEpisodeVal::Link(l) => {
                        (l.clone(), format!("{prefix}Серия {ep_key}"), None)
                    }
                    KodikEpisodeVal::Obj {
                        link,
                        title,
                        screenshots,
                    } => (
                        link.clone(),
                        title
                            .clone()
                            .filter(|s| !s.trim().is_empty())
                            .map(|t| format!("{prefix}{t}"))
                            .unwrap_or_else(|| format!("{prefix}Серия {ep_key}")),
                        screenshots.first().cloned(),
                    ),
                };
                eps.push(EpisodeInfo {
                    number: display_num,
                    title: ep_title,
                    preview,
                    duration: None,
                    opening: None,
                    ending: None,
                    hls_480: None,
                    hls_720: None,
                    hls_1080: None,
                    hls_4k: None,
                    mp4_480: None,
                    mp4_720: None,
                    embed_url: Some(normalize_embed_url(&raw_link)),
                });
            }
        }
    }

    if eps.is_empty() {
        eps.push(EpisodeInfo {
            number: 1.0,
            title: "Полный плеер Kodik".to_string(),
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
            embed_url: Some(normalize_embed_url(&item.link)),
        });
    } else if !multi_season {
        eps.sort_by(|a, b| {
            a.number
                .partial_cmp(&b.number)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
    }
    eps
}

fn map_kodik_translation(item: &KodikItem) -> TranslationOption {
    let episodes = parse_kodik_episodes(item);
    let episodes_count = (episodes.len() as i32)
        .max(item.episodes_count.unwrap_or(1))
        .max(1);

    TranslationOption {
        id: format!("kodik-{}-{}", item.translation.id, item.id),
        provider: "kodik".to_string(),
        title: format!("Kodik • {}", item.translation.title),
        kind: if item.translation.kind == "subtitles" {
            "subtitles".to_string()
        } else {
            "voice".to_string()
        },
        quality: item.quality.clone().unwrap_or_else(|| "720p".to_string()),
        episodes_count,
        embed_url: Some(normalize_embed_url(&item.link)),
        episodes,
    }
}

fn map_kodik_card(item: &KodikItem) -> AnimeCard {
    let md = item.material_data.as_ref();
    let poster = md
        .and_then(|m| m.anime_poster_url.clone().or_else(|| m.poster_url.clone()))
        .unwrap_or_default();
    let genres = md
        .map(|m| {
            if !m.anime_genres.is_empty() {
                m.anime_genres.clone()
            } else {
                m.genres.clone()
            }
        })
        .unwrap_or_default();
    let status_raw = md
        .and_then(|m| m.anime_status.as_deref())
        .unwrap_or("released");
    let is_ongoing = status_raw == "ongoing";
    let shikimori_id = item
        .shikimori_id
        .as_deref()
        .and_then(|s| s.parse::<i64>().ok());

    AnimeCard {
        id: format!("kodik:{}", item.id),
        aniliberty_id: None,
        shikimori_id,
        mal_id: shikimori_id,
        title: item.title.clone(),
        title_en: item.title_orig.clone(),
        poster,
        year: item.year,
        kind: md
            .and_then(|m| m.anime_kind.clone())
            .unwrap_or_else(|| {
                if item.media_type == "anime" {
                    "Movie".into()
                } else {
                    "TV".into()
                }
            })
            .to_uppercase(),
        status: if is_ongoing {
            "Онгоинг".into()
        } else {
            "Вышел".into()
        },
        is_ongoing,
        rating: md.and_then(|m| m.shikimori_rating),
        shikimori_rating: md.and_then(|m| m.shikimori_rating),
        episodes_total: md.and_then(|m| m.episodes_total).or(item.episodes_count),
        episodes_aired: md.and_then(|m| m.episodes_aired).or(item.episodes_count),
        age_rating: md.and_then(|m| m.minimal_age).map(|a| format!("{a}+")),
        genres,
        description: md.and_then(|m| m.description.clone()),
        publish_day: None,
        publish_day_num: None,
        source: "kodik".to_string(),
        airing_at: None,
        next_episode: None,
    }
}

impl KodikClient {
    pub fn new(http: reqwest::Client) -> Self {
        Self { http }
    }

    pub async fn fetch_working_public_token(&self) -> Option<String> {
        let mut tokens = Vec::new();
        for url in PUBLIC_TOKENS_URLS {
            if let Ok(resp) = self.http.get(*url).timeout(Duration::from_millis(3500)).send().await {
                if resp.status().is_success() {
                    if let Ok(file) = resp.json::<TokensFile>().await {
                        for entry in file.stable.into_iter().chain(file.unstable.into_iter()) {
                            let search_ok = entry
                                .functions_availability
                                .get("search")
                                .copied()
                                .unwrap_or(true);
                            if !search_ok {
                                continue;
                            }
                            if let Some(tok) = decrypt_public_token(&entry.tokn) {
                                if !tokens.contains(&tok) {
                                    tokens.push(tok);
                                }
                            }
                        }
                        if !tokens.is_empty() {
                            break;
                        }
                    }
                }
            }
        }
        // Fallback known working public token in case GitHub/jsDelivr are unreachable
        tokens.push("447d179e875efe44217f20d1ee2146be".to_string());

        let probes = futures_util::future::join_all(tokens.into_iter().take(6).map(|tok| async move {
            let ok = tokio::time::timeout(
                Duration::from_millis(3000),
                self.post_search(&[
                    ("token", tok.clone()),
                    ("shikimori_id", "269".to_string()),
                    ("limit", "1".to_string()),
                ]),
            )
            .await
            .ok()
            .and_then(|r| r.ok())
            .is_some();
            if ok { Some(tok) } else { None }
        }))
        .await;
        probes.into_iter().flatten().next()
    }

    async fn post_search(&self, params: &[(&str, String)]) -> AppResult<Vec<KodikItem>> {
        let resp = self
            .http
            .post(format!("{KODIK_BASE}/search"))
            .query(params)
            .timeout(Duration::from_secs(6))
            .send()
            .await?;

        let status = resp.status();
        let text = resp.text().await?;
        let parsed: KodikSearchResp = serde_json::from_str(&text).map_err(|_| {
            AppError::Provider(format!("Kodik вернул некорректный ответ ({status})"))
        })?;

        if let Some(err) = parsed.error {
            return Err(AppError::Provider(format!("Kodik API: {err}")));
        }
        if !status.is_success() {
            return Err(AppError::Provider(format!("Kodik HTTP {status}")));
        }

        Ok(parsed.results)
    }

    pub async fn list_popular(&self, token: &str, limit: u32) -> AppResult<Vec<AnimeCard>> {
        let resp = self
            .http
            .post(format!("{KODIK_BASE}/list"))
            .query(&[
                ("token", token.trim().to_string()),
                ("types", "anime,anime-serial".to_string()),
                ("with_material_data", "true".to_string()),
                ("limit", limit.clamp(1, 50).to_string()),
                ("sort", "shikimori_rating".to_string()),
            ])
            .timeout(Duration::from_secs(6))
            .send()
            .await?;

        let status = resp.status();
        let text = resp.text().await?;
        let parsed: KodikSearchResp = serde_json::from_str(&text).map_err(|_| {
            AppError::Provider(format!("Kodik list вернул некорректный ответ ({status})"))
        })?;

        let mut seen: HashMap<String, usize> = HashMap::new();
        let mut cards = Vec::new();
        for item in &parsed.results {
            let key = item
                .shikimori_id
                .clone()
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| item.title.to_lowercase());
            if !seen.contains_key(&key) {
                seen.insert(key, cards.len());
                cards.push(map_kodik_card(item));
            }
        }
        Ok(cards)
    }

    pub async fn translations_by_shikimori(
        &self,
        token: &str,
        shikimori_id: i64,
    ) -> AppResult<Vec<TranslationOption>> {
        let params = vec![
            ("token", token.trim().to_string()),
            ("shikimori_id", shikimori_id.to_string()),
            ("with_episodes", "true".to_string()),
            ("limit", "40".to_string()),
        ];
        let items = self.post_search(&params).await?;
        Ok(items.iter().map(map_kodik_translation).collect())
    }

    /// Smart lookup: queries BOTH shikimori_id AND English/Russian title so mismatched IDs
    /// (e.g. Hunter x Hunter 2011 mapped to 1999 id=136 on AniLiberty instead of 11061!) still find ALL 148 episodes!
    pub async fn translations_smart(
        &self,
        token: &str,
        shikimori_id: Option<i64>,
        title_ru: &str,
        title_en: Option<&str>,
        expected_episodes: Option<i32>,
    ) -> AppResult<Vec<TranslationOption>> {
        let mut by_id = if let Some(sid) = shikimori_id {
            self.translations_by_shikimori(token, sid)
                .await
                .unwrap_or_default()
        } else {
            vec![]
        };

        let max_by_id = by_id.iter().map(|t| t.episodes_count).max().unwrap_or(0);
        let need_title_search = by_id.is_empty()
            || expected_episodes
                .map(|exp| exp > 12 && max_by_id < (exp * 80 / 100))
                .unwrap_or(false);

        if need_title_search {
            let query_title = title_en
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(title_ru);
            let params = vec![
                ("token", token.trim().to_string()),
                ("title", query_title.to_string()),
                ("types", "anime,anime-serial".to_string()),
                ("with_episodes", "true".to_string()),
                ("limit", "35".to_string()),
            ];
            if let Ok(raw_items) = self.post_search(&params).await {
                // If expected_episodes is known (like Hunter x Hunter = 148), prioritize items matching that series
                let best_shiki = if let Some(exp) = expected_episodes {
                    raw_items
                        .iter()
                        .filter(|it| it.episodes_count.unwrap_or(0) >= (exp * 75 / 100))
                        .find_map(|it| it.shikimori_id.clone())
                } else {
                    raw_items.first().and_then(|it| it.shikimori_id.clone())
                };

                for item in &raw_items {
                    let take = match (&best_shiki, &item.shikimori_id) {
                        (Some(bs), Some(is)) => bs == is,
                        (None, _) => true,
                        _ => false,
                    };
                    if take {
                        by_id.push(map_kodik_translation(item));
                    }
                }
            }
        }

        // Deduplicate by translation title keeping the one with the MOST episodes!
        by_id.sort_by(|a, b| b.episodes_count.cmp(&a.episodes_count));
        let mut seen = HashSet::new();
        let deduped: Vec<TranslationOption> = by_id
            .into_iter()
            .filter(|t| seen.insert(t.title.clone()))
            .collect();
        Ok(deduped)
    }

    pub async fn search_deduped(&self, token: &str, query: &str) -> AppResult<Vec<AnimeCard>> {
        let trimmed = query.trim();
        let mut params = vec![
            ("token", token.trim().to_string()),
            ("types", "anime,anime-serial".to_string()),
            ("with_material_data", "true".to_string()),
            ("limit", "40".to_string()),
        ];
        if trimmed.chars().all(|c| c.is_ascii_digit()) && !trimmed.is_empty() {
            params.push(("shikimori_id", trimmed.to_string()));
        } else {
            params.push(("title", trimmed.to_string()));
        }

        let items = self.post_search(&params).await?;
        let mut seen: HashMap<String, usize> = HashMap::new();
        let mut cards = Vec::new();
        for item in &items {
            let key = item
                .shikimori_id
                .clone()
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| item.title.to_lowercase());
            if !seen.contains_key(&key) {
                seen.insert(key, cards.len());
                cards.push(map_kodik_card(item));
            }
        }
        Ok(cards)
    }

    pub async fn find_first_by_shikimori(&self, token: &str, shiki_id: i64) -> Option<String> {
        let params = vec![
            ("token", token.trim().to_string()),
            ("shikimori_id", shiki_id.to_string()),
            ("limit", "1".to_string()),
        ];
        let items = self.post_search(&params).await.ok()?;
        items.first().map(|i| format!("kodik:{}", i.id))
    }

    pub async fn get_by_id(
        &self,
        token: &str,
        kodik_id: &str,
    ) -> AppResult<(AnimeDetails, Vec<TranslationOption>)> {
        let params = vec![
            ("token", token.trim().to_string()),
            ("id", kodik_id.to_string()),
            ("with_episodes", "true".to_string()),
            ("with_material_data", "true".to_string()),
        ];
        let items = self.post_search(&params).await?;
        let first = items
            .first()
            .ok_or_else(|| AppError::NotFound(format!("Kodik элемент {kodik_id} не найден")))?;

        let card = map_kodik_card(first);
        let studios = first
            .material_data
            .as_ref()
            .map(|m| m.anime_studios.clone())
            .unwrap_or_default();
        let duration = first.material_data.as_ref().and_then(|m| m.duration);
        let episodes = parse_kodik_episodes(first);

        let translations = if let Some(shiki_id) = card.shikimori_id {
            self.translations_by_shikimori(token, shiki_id)
                .await
                .unwrap_or_else(|_| vec![map_kodik_translation(first)])
        } else {
            vec![map_kodik_translation(first)]
        };

        let mut facts = Vec::new();
        if let Some(d) = duration {
            facts.push(format!("Длительность: ~{d} мин."));
        }
        if let Some(shiki) = card.shikimori_rating {
            facts.push(format!("Рейтинг Shikimori: {shiki:.2}"));
        }

        let details = AnimeDetails {
            card,
            banner: None,
            studios,
            facts,
            characters: vec![],
            voice_team: vec![],
            franchises: vec![],
            episodes,
            average_duration: duration,
            season: None,
        };

        Ok((details, translations))
    }
}
