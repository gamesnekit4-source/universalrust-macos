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
const FALLBACK_PUBLIC_TOKEN: &str = "447d179e875efe44217f20d1ee2146be";
/// Strictly non-anime movies, series, cartoons, and documentaries!
const MEDIA_TYPES: &str =
    "foreign-serial,russian-serial,foreign-movie,russian-movie,cartoon-serial,soviet-cartoon,documentary-serial,multi-part-film";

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
    genres: Vec<String>,
    #[serde(default)]
    countries: Vec<String>,
    #[serde(default)]
    kinopoisk_rating: Option<f64>,
    #[serde(default)]
    imdb_rating: Option<f64>,
    #[serde(default)]
    episodes_total: Option<i32>,
    #[serde(default)]
    episodes_aired: Option<i32>,
    #[serde(default)]
    duration: Option<i32>,
    #[serde(default)]
    minimal_age: Option<i32>,
    #[serde(default)]
    actors: Vec<String>,
    #[serde(default)]
    directors: Vec<String>,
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
    kinopoisk_id: Option<String>,
    #[serde(default)]
    imdb_id: Option<String>,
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

fn normalize_imdb(raw: Option<&str>) -> Option<String> {
    let s = raw?.trim();
    if s.is_empty() {
        return None;
    }
    if s.starts_with("tt") {
        Some(s.to_string())
    } else if s.chars().all(|c| c.is_ascii_digit()) {
        Some(format!("tt{:0>7}", s))
    } else {
        None
    }
}

fn parse_kodik_episodes(item: &KodikItem) -> Vec<EpisodeInfo> {
    let mut eps = Vec::new();
    let has_main_season = item.seasons.keys().any(|k| k != "0");
    let mut season_keys: Vec<(&String, i32)> = item
        .seasons
        .keys()
        .filter(|k| !has_main_season || k.as_str() != "0")
        .map(|k| (k, k.parse::<i32>().unwrap_or(1)))
        .collect();
    season_keys.sort_by_key(|(_, n)| *n);

    let multi_season = season_keys.len() > 1;
    let mut seq = 0i32;

    for (sk, snum) in season_keys {
        if let Some(season) = item.seasons.get(sk) {
            let mut ep_entries: Vec<(&String, f64, &KodikEpisodeVal)> = season
                .episodes
                .iter()
                .map(|(k, v)| (k, k.parse::<f64>().unwrap_or(1.0), v))
                .collect();
            ep_entries.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));

            for (ep_key, _, val) in ep_entries {
                seq += 1;
                let prefix = if multi_season {
                    format!("Сезон {snum} · ")
                } else {
                    String::new()
                };
                let (raw_link, ep_title, preview) = match val {
                    KodikEpisodeVal::Link(l) => (l.clone(), format!("{prefix}Серия {ep_key}"), None),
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
                    number: seq as f64,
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
            title: item.title.clone(),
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
    }

    eps
}

fn item_to_card(item: &KodikItem) -> Option<AnimeCard> {
    // Reject any anime types strictly
    if item.media_type.contains("anime") {
        return None;
    }
    let mat = item.material_data.as_ref();
    let kp_id = item.kinopoisk_id.as_deref().and_then(|s| s.parse::<i64>().ok());
    let imdb_id = normalize_imdb(item.imdb_id.as_deref());
    let id = if let Some(ref im) = imdb_id {
        im.clone()
    } else if let Some(kp) = kp_id {
        format!("kp:{kp}")
    } else {
        format!("kdk:{}", item.id)
    };
    let is_serial = item.media_type.contains("serial") || item.media_type == "multi-part-film";
    let kind = match item.media_type.as_str() {
        "foreign-serial" | "russian-serial" => "Сериал",
        "multi-part-film" => "Мини-сериал",
        "cartoon-serial" => "Мультсериал",
        "soviet-cartoon" => "Мультфильм",
        "documentary-serial" => "Документальный",
        _ => "Фильм",
    }
    .to_string();

    let kp_r = mat.and_then(|m| m.kinopoisk_rating).filter(|&x| x > 0.0);
    let imdb_r = mat.and_then(|m| m.imdb_rating).filter(|&x| x > 0.0);

    Some(AnimeCard {
        id,
        aniliberty_id: None,
        shikimori_id: kp_id,
        mal_id: None,
        imdb_id,
        kinopoisk_id: kp_id,
        tmdb_id: None,
        title: item.title.clone(),
        title_en: item.title_orig.clone().filter(|s| !s.trim().is_empty()),
        poster: mat.and_then(|m| m.poster_url.clone()).unwrap_or_default(),
        year: item.year,
        kind,
        status: if is_serial { "Сериал".into() } else { "Вышел".into() },
        is_ongoing: false,
        rating: imdb_r.or(kp_r),
        shikimori_rating: kp_r,
        kinopoisk_rating: kp_r,
        episodes_total: mat.and_then(|m| m.episodes_total).or(item.episodes_count),
        episodes_aired: mat.and_then(|m| m.episodes_aired).or(item.episodes_count),
        age_rating: mat.and_then(|m| m.minimal_age).map(|a| format!("{a}+")),
        genres: mat.map(|m| m.genres.clone()).unwrap_or_default(),
        countries: mat.map(|m| m.countries.clone()).unwrap_or_default(),
        description: mat.and_then(|m| m.description.clone()),
        publish_day: None,
        publish_day_num: None,
        source: "kodik".into(),
        airing_at: None,
        next_episode: None,
    })
}

fn item_to_translation(item: &KodikItem) -> TranslationOption {
    let eps = parse_kodik_episodes(item);
    let eps_count = (eps.len() as i32).max(item.episodes_count.unwrap_or(1));
    let kind = if item.translation.kind == "subtitles" {
        "subtitles"
    } else {
        "voice"
    };
    TranslationOption {
        id: format!("kodik:{}:{}", item.id, item.translation.id),
        provider: "kodik".into(),
        title: format!("Kodik · {}", item.translation.title),
        kind: kind.into(),
        quality: item.quality.clone().unwrap_or_else(|| "720p HD".into()),
        episodes_count: eps_count,
        embed_url: Some(normalize_embed_url(&item.link)),
        episodes: eps,
    }
}

impl KodikClient {
    pub fn new(http: reqwest::Client) -> Self {
        Self { http }
    }

    pub async fn fetch_working_public_token(&self) -> Option<String> {
        let mut candidates = Vec::new();
        let mut seen = HashSet::new();

        for url in PUBLIC_TOKENS_URLS {
            let Ok(resp) = self
                .http
                .get(*url)
                .timeout(Duration::from_millis(3800))
                .send()
                .await
            else {
                continue;
            };
            let Ok(parsed) = resp.json::<TokensFile>().await else {
                continue;
            };
            for entry in parsed.stable.iter().chain(parsed.unstable.iter()) {
                if !entry.functions_availability.get("search").copied().unwrap_or(true) {
                    continue;
                }
                if let Some(tok) = decrypt_public_token(&entry.tokn) {
                    if seen.insert(tok.clone()) {
                        candidates.push(tok);
                    }
                }
            }
            if !candidates.is_empty() {
                break;
            }
        }

        if seen.insert(FALLBACK_PUBLIC_TOKEN.to_string()) {
            candidates.push(FALLBACK_PUBLIC_TOKEN.to_string());
        }

        let checks = futures_util::future::join_all(candidates.into_iter().take(6).map(|tok| {
            let client = self.clone();
            async move {
                if client.validate_token(&tok).await {
                    Some(tok)
                } else {
                    None
                }
            }
        }))
        .await;
        checks.into_iter().flatten().next()
    }

    async fn validate_token(&self, token: &str) -> bool {
        let Ok(resp) = self
            .http
            .get(format!("{KODIK_BASE}/list"))
            .query(&[("token", token), ("types", MEDIA_TYPES), ("limit", "1")])
            .timeout(Duration::from_millis(2800))
            .send()
            .await
        else {
            return false;
        };
        if !resp.status().is_success() {
            return false;
        }
        let Ok(body) = resp.json::<KodikSearchResp>().await else {
            return false;
        };
        body.error.is_none() && !body.results.is_empty()
    }

    pub async fn list_popular(&self, token: &str, limit: u32) -> AppResult<Vec<AnimeCard>> {
        let resp: KodikSearchResp = self
            .http
            .get(format!("{KODIK_BASE}/list"))
            .query(&[
                ("token", token),
                ("types", MEDIA_TYPES),
                ("limit", &(limit * 2).min(100).to_string()),
                ("with_material_data", "true"),
            ])
            .timeout(Duration::from_millis(3800))
            .send()
            .await
            .map_err(|e| AppError::Upstream(format!("Kodik list: {e}")))?
            .json()
            .await
            .map_err(|e| AppError::Upstream(format!("Kodik parse: {e}")))?;

        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for item in &resp.results {
            if let Some(card) = item_to_card(item) {
                if seen.insert(card.id.clone()) && seen.insert(card.title.to_lowercase()) {
                    out.push(card);
                    if out.len() >= limit as usize {
                        break;
                    }
                }
            }
        }
        Ok(out)
    }

    pub async fn search_deduped(&self, token: &str, query: &str) -> AppResult<Vec<AnimeCard>> {
        let resp: KodikSearchResp = self
            .http
            .get(format!("{KODIK_BASE}/search"))
            .query(&[
                ("token", token),
                ("title", query),
                ("types", MEDIA_TYPES),
                ("limit", "40"),
                ("with_material_data", "true"),
            ])
            .timeout(Duration::from_millis(2600))
            .send()
            .await
            .map_err(|e| AppError::Upstream(format!("Kodik search: {e}")))?
            .json()
            .await
            .map_err(|e| AppError::Upstream(format!("Kodik search parse: {e}")))?;

        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for item in &resp.results {
            if let Some(card) = item_to_card(item) {
                if seen.insert(card.id.clone()) {
                    out.push(card);
                }
            }
        }
        Ok(out)
    }

    pub async fn get_by_id(&self, token: &str, kodik_id: &str) -> Option<(AnimeDetails, Vec<TranslationOption>)> {
        let resp: KodikSearchResp = self
            .http
            .get(format!("{KODIK_BASE}/search"))
            .query(&[
                ("token", token),
                ("id", kodik_id),
                ("with_material_data", "true"),
                ("with_episodes", "true"),
            ])
            .timeout(Duration::from_secs(10))
            .send()
            .await
            .ok()?
            .json()
            .await
            .ok()?;

        let first = resp.results.first()?;
        let card = item_to_card(first)?;
        let mat = first.material_data.as_ref();
        let translations: Vec<TranslationOption> =
            resp.results.iter().map(item_to_translation).collect();
        let episodes = translations
            .first()
            .map(|t| t.episodes.clone())
            .unwrap_or_default();

        let characters = mat
            .map(|m| {
                m.actors
                    .iter()
                    .take(14)
                    .map(|a| crate::models::CharacterInfo {
                        name: a.clone(),
                        native_name: None,
                        role: "Актёр".into(),
                        image: None,
                        voice_actor: None,
                    })
                    .collect()
            })
            .unwrap_or_default();

        let details = AnimeDetails {
            banner: card.imdb_id.as_ref().map(|im| {
                format!("https://images.metahub.space/background/medium/{im}/img")
            }),
            studios: card.countries.clone(),
            facts: vec![],
            characters,
            voice_team: vec![],
            franchises: vec![],
            episodes,
            average_duration: mat.and_then(|m| m.duration),
            season: None,
            slogan: None,
            budget: None,
            box_office: None,
            directors: mat.map(|m| m.directors.clone()).unwrap_or_default(),
            trailer_url: None,
            card,
        };
        Some((details, translations))
    }

    async fn query_translations_once(
        &self,
        token: &str,
        key: &str,
        val: String,
        strict: bool,
    ) -> Vec<TranslationOption> {
        let mut params: Vec<(&str, String)> = vec![
            ("token", token.to_string()),
            ("types", MEDIA_TYPES.to_string()),
            ("with_episodes", "true".into()),
            ("limit", "40".into()),
            (key, val),
        ];
        if strict {
            params.push(("strict", "true".into()));
        }
        let resp = match self
            .http
            .get(format!("{KODIK_BASE}/search"))
            .query(&params)
            .timeout(Duration::from_millis(2800))
            .send()
            .await
        {
            Ok(r) if r.status().is_success() => r,
            _ => return vec![],
        };
        let Ok(parsed) = resp.json::<KodikSearchResp>().await else {
            return vec![];
        };
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for item in &parsed.results {
            if item.media_type.contains("anime") {
                continue;
            }
            if seen.insert(item.translation.id) {
                out.push(item_to_translation(item));
            }
        }
        out.sort_by(|a, b| b.episodes_count.cmp(&a.episodes_count));
        out
    }

    pub async fn translations_smart(
        &self,
        token: &str,
        kp_id: Option<i64>,
        imdb_id: Option<&str>,
        title: Option<&str>,
    ) -> Vec<TranslationOption> {
        if let Some(kp) = kp_id {
            let res = self
                .query_translations_once(token, "kinopoisk_id", kp.to_string(), false)
                .await;
            if !res.is_empty() {
                return res;
            }
        }
        if let Some(im) = imdb_id {
            let res = self
                .query_translations_once(token, "imdb_id", im.to_string(), false)
                .await;
            if !res.is_empty() {
                return res;
            }
        }
        if let Some(t) = title.filter(|s| !s.trim().is_empty()) {
            return self
                .query_translations_once(token, "title", t.trim().to_string(), true)
                .await;
        }
        vec![]
    }
}
