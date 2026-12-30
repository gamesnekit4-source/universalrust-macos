use std::collections::HashSet;
use std::time::Duration;

use serde::Deserialize;
use serde_json::Value;

use crate::models::{AnimeCard, AnimeDetails, CharacterInfo, EpisodeInfo, VoiceMember};

const CINEMETA_BASE: &str = "https://v3-cinemeta.strem.io";
const IMDB_SUGGEST_BASE: &str = "https://v3.sg.media-imdb.com/suggestion/x";

#[derive(Clone)]
pub struct CinemetaClient {
    http: reqwest::Client,
}

#[derive(Debug, Deserialize)]
struct CatalogResp {
    #[serde(default)]
    metas: Vec<Value>,
}

fn translate_genre_en_to_ru(g: &str) -> String {
    match g.to_lowercase().as_str() {
        "drama" => "Драма",
        "comedy" => "Комедия",
        "action" => "Боевик",
        "sci-fi" | "science fiction" => "Фантастика",
        "fantasy" => "Фэнтези",
        "thriller" => "Триллер",
        "crime" => "Криминал",
        "mystery" => "Детектив",
        "horror" => "Ужасы",
        "adventure" => "Приключения",
        "romance" => "Мелодрама",
        "family" => "Семейный",
        "documentary" => "Документальный",
        "biography" => "Биография",
        "war" => "Военный",
        "history" => "Исторический",
        "western" => "Вестерн",
        "music" | "musical" => "Мюзикл",
        "sport" => "Спорт",
        "animation" => "Мультфильм",
        other => other,
    }
    .to_string()
}

fn parse_year(v: &Value) -> Option<i32> {
    if let Some(y) = v.get("year").and_then(|x| x.as_i64()) {
        return Some(y as i32);
    }
    if let Some(s) = v
        .get("releaseInfo")
        .or_else(|| v.get("year"))
        .and_then(|x| x.as_str())
    {
        let digits: String = s.chars().take_while(|c| c.is_ascii_digit()).collect();
        return digits.parse::<i32>().ok();
    }
    None
}

fn parse_rating(v: &Value) -> Option<f64> {
    match v.get("imdbRating") {
        Some(Value::String(s)) => s.trim().parse::<f64>().ok().filter(|&x| x > 0.0),
        Some(Value::Number(n)) => n.as_f64().filter(|&x| x > 0.0),
        _ => None,
    }
}

fn str_list(v: &Value, key: &str) -> Vec<String> {
    v.get(key)
        .and_then(|x| x.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|e| e.as_str().map(|s| s.trim().to_string()))
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

fn meta_to_card(m: &Value) -> Option<AnimeCard> {
    let imdb_id = m
        .get("imdb_id")
        .or_else(|| m.get("id"))
        .and_then(|x| x.as_str())?
        .trim()
        .to_string();
    if !imdb_id.starts_with("tt") {
        return None;
    }
    let title = m.get("name").and_then(|x| x.as_str())?.trim().to_string();
    let raw_type = m.get("type").and_then(|x| x.as_str()).unwrap_or("movie");
    let raw_genres = str_list(m, "genres").into_iter().chain(str_list(m, "genre")).collect::<Vec<_>>();
    // Filter out anime-only entries from Animation if Japanese anime? Keep Western animation like Arcane, Rick & Morty, Simpsons!
    let mut seen_g = HashSet::new();
    let genres: Vec<String> = raw_genres
        .into_iter()
        .map(|g| translate_genre_en_to_ru(&g))
        .filter(|g| seen_g.insert(g.clone()))
        .collect();

    let is_anim = genres.iter().any(|g| g == "Мультфильм");
    let kind = if raw_type == "series" {
        if is_anim { "Мультсериал" } else { "Сериал" }
    } else if is_anim {
        "Мультфильм"
    } else {
        "Фильм"
    }
    .to_string();

    let poster = m
        .get("poster")
        .and_then(|x| x.as_str())
        .map(|s| s.to_string())
        .unwrap_or_else(|| format!("https://images.metahub.space/poster/medium/{imdb_id}/img"));
    let release_info = m
        .get("releaseInfo")
        .and_then(|x| x.as_str())
        .unwrap_or_default();
    let is_ongoing = raw_type == "series"
        && (release_info.ends_with('-') || release_info.ends_with('–') || m.get("status").and_then(|x| x.as_str()) == Some("Continuing"));

    let countries = m
        .get("country")
        .and_then(|x| x.as_str())
        .map(|c| c.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect())
        .unwrap_or_default();

    Some(AnimeCard {
        id: imdb_id.clone(),
        aniliberty_id: None,
        shikimori_id: None,
        mal_id: None,
        imdb_id: Some(imdb_id),
        kinopoisk_id: None,
        tmdb_id: None,
        title,
        title_en: None,
        poster,
        year: parse_year(m),
        kind,
        status: if raw_type != "series" {
            "Вышел".into()
        } else if is_ongoing {
            "Идёт показ".into()
        } else {
            "Завершён".into()
        },
        is_ongoing,
        rating: parse_rating(m),
        shikimori_rating: None,
        kinopoisk_rating: None,
        episodes_total: if raw_type == "series" { None } else { Some(1) },
        episodes_aired: if raw_type == "series" { None } else { Some(1) },
        age_rating: None,
        genres,
        countries,
        description: m.get("description").and_then(|x| x.as_str()).map(|s| s.to_string()),
        publish_day: None,
        publish_day_num: None,
        source: "cinemeta".into(),
        airing_at: None,
        next_episode: None,
    })
}

impl CinemetaClient {
    pub fn new(http: reqwest::Client) -> Self {
        Self { http }
    }

    pub async fn catalog(
        &self,
        media_type: &str, // "series" | "movie"
        catalog_id: &str, // "top" | "imdbRating"
        genre_en: Option<&str>,
        skip: u32,
    ) -> Vec<AnimeCard> {
        let url = match (genre_en, skip) {
            (Some(g), s) if s > 0 => format!(
                "{CINEMETA_BASE}/catalog/{media_type}/{catalog_id}/genre={}&skip={s}.json",
                url::form_urlencoded::byte_serialize(g.as_bytes()).collect::<String>()
            ),
            (Some(g), _) => format!(
                "{CINEMETA_BASE}/catalog/{media_type}/{catalog_id}/genre={}.json",
                url::form_urlencoded::byte_serialize(g.as_bytes()).collect::<String>()
            ),
            (None, s) if s > 0 => {
                format!("{CINEMETA_BASE}/catalog/{media_type}/{catalog_id}/skip={s}.json")
            }
            (None, _) => format!("{CINEMETA_BASE}/catalog/{media_type}/{catalog_id}.json"),
        };

        let Ok(resp) = self
            .http
            .get(&url)
            .timeout(Duration::from_secs(10))
            .send()
            .await
        else {
            return vec![];
        };
        let Ok(parsed) = resp.json::<CatalogResp>().await else {
            return vec![];
        };
        parsed.metas.iter().filter_map(meta_to_card).collect()
    }

    pub async fn search(&self, query: &str) -> Vec<AnimeCard> {
        let q_enc: String = url::form_urlencoded::byte_serialize(query.trim().as_bytes()).collect();
        let s_url = format!("{CINEMETA_BASE}/catalog/series/top/search={q_enc}.json");
        let m_url = format!("{CINEMETA_BASE}/catalog/movie/top/search={q_enc}.json");

        let (sr, mr) = tokio::join!(
            self.http.get(&s_url).timeout(Duration::from_secs(8)).send(),
            self.http.get(&m_url).timeout(Duration::from_secs(8)).send()
        );

        let mut out = Vec::new();
        let mut seen = HashSet::new();
        for res in [sr, mr] {
            if let Ok(r) = res {
                if let Ok(parsed) = r.json::<CatalogResp>().await {
                    for card in parsed.metas.iter().filter_map(meta_to_card) {
                        if seen.insert(card.id.clone()) {
                            out.push(card);
                        }
                    }
                }
            }
        }
        out
    }

    /// Global IMDb Suggestion API — finds even the most obscure films & TV shows worldwide!
    pub async fn imdb_suggest(&self, query: &str) -> Vec<AnimeCard> {
        let clean: String = query
            .trim()
            .to_lowercase()
            .chars()
            .filter(|c| c.is_alphanumeric() || c.is_whitespace())
            .collect();
        if clean.len() < 2 {
            return vec![];
        }
        let q_enc: String = url::form_urlencoded::byte_serialize(clean.as_bytes()).collect();
        let url = format!("{IMDB_SUGGEST_BASE}/{q_enc}.json");
        let Ok(resp) = self
            .http
            .get(&url)
            .timeout(Duration::from_secs(7))
            .send()
            .await
        else {
            return vec![];
        };
        let Ok(val) = resp.json::<Value>().await else {
            return vec![];
        };
        let Some(items) = val.get("d").and_then(|d| d.as_array()) else {
            return vec![];
        };

        let mut out = Vec::new();
        for item in items {
            let Some(id) = item.get("id").and_then(|x| x.as_str()) else {
                continue;
            };
            if !id.starts_with("tt") {
                continue;
            }
            let qid = item.get("qid").and_then(|x| x.as_str()).unwrap_or("");
            if !matches!(
                qid,
                "movie" | "tvSeries" | "tvMiniSeries" | "tvMovie" | "tvSpecial"
            ) {
                continue;
            }
            let title = item
                .get("l")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            if title.is_empty() {
                continue;
            }
            let poster = item
                .get("i")
                .and_then(|i| i.get("imageUrl"))
                .and_then(|u| u.as_str())
                .map(|s| s.to_string())
                .unwrap_or_else(|| format!("https://images.metahub.space/poster/medium/{id}/img"));
            let is_series = matches!(qid, "tvSeries" | "tvMiniSeries");
            out.push(AnimeCard {
                id: id.to_string(),
                aniliberty_id: None,
                shikimori_id: None,
                mal_id: None,
                imdb_id: Some(id.to_string()),
                kinopoisk_id: None,
                tmdb_id: None,
                title,
                title_en: None,
                poster,
                year: item.get("y").and_then(|y| y.as_i64()).map(|y| y as i32),
                kind: match qid {
                    "tvSeries" => "Сериал",
                    "tvMiniSeries" => "Мини-сериал",
                    _ => "Фильм",
                }
                .into(),
                status: if is_series { "Сериал".into() } else { "Вышел".into() },
                is_ongoing: false,
                rating: None,
                shikimori_rating: None,
                kinopoisk_rating: None,
                episodes_total: if is_series { None } else { Some(1) },
                episodes_aired: if is_series { None } else { Some(1) },
                age_rating: None,
                genres: vec![],
                countries: vec![],
                description: item.get("s").and_then(|s| s.as_str()).map(|s| format!("В ролях: {s}")),
                publish_day: None,
                publish_day_num: None,
                source: "imdb".into(),
                airing_at: None,
                next_episode: None,
            });
        }
        out
    }

    pub async fn meta(&self, imdb_id: &str) -> Option<(AnimeDetails, Vec<(i32, i32, String, Option<String>)>)> {
        let s_url = format!("{CINEMETA_BASE}/meta/series/{imdb_id}.json");
        let m_url = format!("{CINEMETA_BASE}/meta/movie/{imdb_id}.json");
        let (sr, mr) = tokio::join!(
            self.http.get(&s_url).timeout(Duration::from_secs(8)).send(),
            self.http.get(&m_url).timeout(Duration::from_secs(8)).send()
        );

        let mut meta_val: Option<Value> = None;
        for res in [sr, mr] {
            if let Ok(r) = res {
                if r.status().is_success() {
                    if let Ok(v) = r.json::<Value>().await {
                        if let Some(m) = v.get("meta") {
                            if m.get("name").and_then(|x| x.as_str()).is_some() {
                                meta_val = Some(m.clone());
                                break;
                            }
                        }
                    }
                }
            }
        }
        let m = meta_val?;
        let mut card = meta_to_card(&m)?;
        let banner = m
            .get("background")
            .and_then(|x| x.as_str())
            .map(|s| s.to_string())
            .or_else(|| Some(format!("https://images.metahub.space/background/medium/{imdb_id}/img")));

        let cast = str_list(&m, "cast");
        let directors = str_list(&m, "director");
        let writers = str_list(&m, "writer");
        let awards = m.get("awards").and_then(|x| x.as_str()).map(|s| s.trim().to_string());
        let runtime = m.get("runtime").and_then(|x| x.as_str()).and_then(|s| {
            let digits: String = s.chars().take_while(|c| c.is_ascii_digit()).collect();
            digits.parse::<i32>().ok()
        });

        let mut ep_tuples: Vec<(i32, i32, String, Option<String>)> = Vec::new();
        let mut episodes = Vec::new();
        if let Some(videos) = m.get("videos").and_then(|v| v.as_array()) {
            let mut raw_eps: Vec<(i32, i32, String, Option<String>)> = videos
                .iter()
                .filter_map(|v| {
                    let s = v.get("season").and_then(|x| x.as_i64()).unwrap_or(1) as i32;
                    let e = v.get("episode").or_else(|| v.get("number")).and_then(|x| x.as_i64())? as i32;
                    if s <= 0 || e <= 0 {
                        return None;
                    }
                    let title = v
                        .get("name")
                        .or_else(|| v.get("title"))
                        .and_then(|x| x.as_str())
                        .unwrap_or("")
                        .trim()
                        .to_string();
                    let thumb = v.get("thumbnail").and_then(|x| x.as_str()).map(|s| s.to_string());
                    Some((s, e, title, thumb))
                })
                .collect();
            raw_eps.sort_by_key(|(s, e, _, _)| (*s, *e));
            let multi = raw_eps.iter().map(|(s, ..)| *s).collect::<HashSet<_>>().len() > 1;
            for (idx, (s, e, name, thumb)) in raw_eps.iter().enumerate() {
                let label = if multi {
                    if name.is_empty() {
                        format!("Сезон {s} · Серия {e}")
                    } else {
                        format!("С{s} · С{e} — {name}")
                    }
                } else if name.is_empty() {
                    format!("Серия {e}")
                } else {
                    format!("Серия {e} — {name}")
                };
                episodes.push(EpisodeInfo {
                    number: (idx + 1) as f64,
                    title: label,
                    preview: thumb.clone(),
                    duration: runtime.map(|r| (r as i64) * 60),
                    opening: None,
                    ending: None,
                    hls_480: None,
                    hls_720: None,
                    hls_1080: None,
                    hls_4k: None,
                    mp4_480: None,
                    mp4_720: None,
                    embed_url: None,
                });
            }
            ep_tuples = raw_eps;
            if !episodes.is_empty() {
                card.episodes_total = Some(episodes.len() as i32);
                card.episodes_aired = Some(episodes.len() as i32);
            }
        }

        let mut facts = Vec::new();
        if let Some(aw) = awards.filter(|s| !s.is_empty()) {
            facts.push(format!("Награды: {aw}"));
        }

        let characters = cast
            .into_iter()
            .take(16)
            .map(|name| CharacterInfo {
                name,
                native_name: None,
                role: "В главной роли".into(),
                image: None,
                voice_actor: None,
            })
            .collect();

        let mut voice_team = Vec::new();
        for d in directors.iter().take(4) {
            voice_team.push(VoiceMember {
                nickname: d.clone(),
                role: "Режиссёр".into(),
            });
        }
        for w in writers.iter().take(3) {
            voice_team.push(VoiceMember {
                nickname: w.clone(),
                role: "Сценарист".into(),
            });
        }

        Some((
            AnimeDetails {
                banner,
                studios: card.countries.clone(),
                facts,
                characters,
                voice_team,
                franchises: vec![],
                episodes,
                average_duration: runtime,
                season: m.get("releaseInfo").and_then(|x| x.as_str()).map(|s| s.to_string()),
                slogan: None,
                budget: None,
                box_office: None,
                directors,
                trailer_url: None,
                card,
            },
            ep_tuples,
        ))
    }
}
