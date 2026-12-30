use std::collections::{BTreeMap, HashSet};
use std::time::Duration;

use chrono::{Datelike, Duration as ChronoDuration, Local};
use serde_json::Value;

use crate::models::{AnimeCard, AnimeExtra, CharacterInfo, ScheduleDay};

const TVMAZE_BASE: &str = "https://api.tvmaze.com";

#[derive(Clone)]
pub struct TvMazeClient {
    http: reqwest::Client,
}

fn strip_html(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut in_tag = false;
    for ch in raw.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out.trim().to_string()
}

fn translate_genre(g: &str) -> String {
    match g.to_lowercase().as_str() {
        "drama" => "Драма",
        "comedy" => "Комедия",
        "action" => "Боевик",
        "science-fiction" | "sci-fi" => "Фантастика",
        "fantasy" => "Фэнтези",
        "thriller" => "Триллер",
        "crime" => "Криминал",
        "mystery" => "Детектив",
        "horror" => "Ужасы",
        "adventure" => "Приключения",
        "romance" => "Мелодрама",
        "family" => "Семейный",
        "documentary" => "Документальный",
        "war" => "Военный",
        "history" => "Исторический",
        "western" => "Вестерн",
        "music" => "Мюзикл",
        "sports" => "Спорт",
        "anime" => "Мультсериал",
        other => other,
    }
    .to_string()
}

fn show_to_card(show: &Value) -> Option<AnimeCard> {
    let tvm_id = show.get("id").and_then(|x| x.as_i64())?;
    let name = show.get("name").and_then(|x| x.as_str())?.trim().to_string();
    let imdb = show
        .get("externals")
        .and_then(|e| e.get("imdb"))
        .and_then(|x| x.as_str())
        .filter(|s| s.starts_with("tt"))
        .map(|s| s.to_string());
    let genres: Vec<String> = show
        .get("genres")
        .and_then(|g| g.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str())
                .filter(|s| !s.eq_ignore_ascii_case("anime"))
                .map(translate_genre)
                .collect()
        })
        .unwrap_or_default();
    // Skip Japanese anime entries in TVMaze
    let is_jp_anim = show.get("type").and_then(|x| x.as_str()) == Some("Animation")
        && show.get("language").and_then(|x| x.as_str()) == Some("Japanese");
    if is_jp_anim {
        return None;
    }

    let poster = show
        .get("image")
        .and_then(|i| i.get("original").or_else(|| i.get("medium")))
        .and_then(|u| u.as_str())
        .unwrap_or("")
        .to_string();
    let year = show
        .get("premiered")
        .and_then(|p| p.as_str())
        .and_then(|s| s.get(..4))
        .and_then(|y| y.parse::<i32>().ok());
    let rating = show
        .get("rating")
        .and_then(|r| r.get("average"))
        .and_then(|x| x.as_f64());
    let status_raw = show.get("status").and_then(|x| x.as_str()).unwrap_or("");
    let is_ongoing = status_raw == "Running";
    let id = imdb.clone().unwrap_or_else(|| format!("tvm:{tvm_id}"));
    let network = show
        .get("network")
        .or_else(|| show.get("webChannel"))
        .and_then(|n| n.get("name"))
        .and_then(|x| x.as_str())
        .map(|s| vec![s.to_string()])
        .unwrap_or_default();

    Some(AnimeCard {
        id,
        aniliberty_id: None,
        shikimori_id: None,
        mal_id: Some(tvm_id),
        imdb_id: imdb,
        kinopoisk_id: None,
        tmdb_id: None,
        title: name,
        title_en: None,
        poster,
        year,
        kind: if show.get("type").and_then(|x| x.as_str()) == Some("Animation") {
            "Мультсериал".into()
        } else {
            "Сериал".into()
        },
        status: if is_ongoing {
            "Идёт показ".into()
        } else {
            "Завершён".into()
        },
        is_ongoing,
        rating,
        shikimori_rating: None,
        kinopoisk_rating: None,
        episodes_total: None,
        episodes_aired: None,
        age_rating: None,
        genres,
        countries: network,
        description: show
            .get("summary")
            .and_then(|s| s.as_str())
            .map(strip_html)
            .filter(|s| !s.is_empty()),
        publish_day: None,
        publish_day_num: None,
        source: "tvmaze".into(),
        airing_at: None,
        next_episode: None,
    })
}

impl TvMazeClient {
    pub fn new(http: reqwest::Client) -> Self {
        Self { http }
    }

    pub async fn search_shows(&self, query: &str) -> Vec<AnimeCard> {
        let Ok(resp) = self
            .http
            .get(format!("{TVMAZE_BASE}/search/shows"))
            .query(&[("q", query.trim())])
            .timeout(Duration::from_secs(8))
            .send()
            .await
        else {
            return vec![];
        };
        let Ok(arr) = resp.json::<Vec<Value>>().await else {
            return vec![];
        };
        arr.iter()
            .filter_map(|item| item.get("show").and_then(show_to_card))
            .take(16)
            .collect()
    }

    /// Fetches rich TV series cast with REAL actor + character portraits & network info!
    pub async fn enrich_series(&self, imdb_id: Option<&str>, title: Option<&str>) -> Option<AnimeExtra> {
        let tvm_id = if let Some(im) = imdb_id {
            let r = self
                .http
                .get(format!("{TVMAZE_BASE}/lookup/shows"))
                .query(&[("imdb", im)])
                .timeout(Duration::from_secs(7))
                .send()
                .await
                .ok()?;
            if r.status().is_success() {
                r.json::<Value>().await.ok()?.get("id")?.as_i64()
            } else {
                None
            }
        } else {
            None
        };

        let show_id = match tvm_id {
            Some(id) => id,
            None => {
                let q = title?.trim();
                if q.is_empty() {
                    return None;
                }
                let r = self
                    .http
                    .get(format!("{TVMAZE_BASE}/singlesearch/shows"))
                    .query(&[("q", q)])
                    .timeout(Duration::from_secs(7))
                    .send()
                    .await
                    .ok()?;
                if !r.status().is_success() {
                    return None;
                }
                r.json::<Value>().await.ok()?.get("id")?.as_i64()?
            }
        };

        let resp = self
            .http
            .get(format!("{TVMAZE_BASE}/shows/{show_id}"))
            .query(&[("embed[]", "cast"), ("embed[]", "images")])
            .timeout(Duration::from_secs(8))
            .send()
            .await
            .ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let show: Value = resp.json().await.ok()?;

        let mut studios = Vec::new();
        for key in ["network", "webChannel"] {
            if let Some(n) = show.get(key).and_then(|x| x.get("name")).and_then(|x| x.as_str()) {
                if !studios.iter().any(|s| s == n) {
                    studios.push(n.to_string());
                }
            }
        }

        let banner = show
            .get("_embedded")
            .and_then(|e| e.get("images"))
            .and_then(|a| a.as_array())
            .and_then(|imgs| {
                imgs.iter()
                    .find(|i| i.get("type").and_then(|t| t.as_str()) == Some("background"))
                    .and_then(|i| {
                        i.get("resolutions")
                            .and_then(|r| r.get("original").or_else(|| r.get("medium")))
                            .and_then(|o| o.get("url"))
                            .and_then(|u| u.as_str())
                    })
                    .map(|s| s.to_string())
            });

        let mut characters = Vec::new();
        let mut seen = HashSet::new();
        if let Some(cast) = show
            .get("_embedded")
            .and_then(|e| e.get("cast"))
            .and_then(|c| c.as_array())
        {
            for entry in cast.iter().take(18) {
                let person = entry.get("person");
                let character = entry.get("character");
                let char_name = character
                    .and_then(|c| c.get("name"))
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let actor_name = person
                    .and_then(|p| p.get("name"))
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let display = if !char_name.is_empty() {
                    char_name.clone()
                } else {
                    actor_name.clone()
                };
                if display.is_empty() || !seen.insert(display.to_lowercase()) {
                    continue;
                }
                let img = character
                    .and_then(|c| c.get("image"))
                    .or_else(|| person.and_then(|p| p.get("image")))
                    .and_then(|i| i.get("medium").or_else(|| i.get("original")))
                    .and_then(|u| u.as_str())
                    .map(|s| s.to_string());
                characters.push(CharacterInfo {
                    name: display,
                    native_name: None,
                    role: "В ролях".into(),
                    image: img,
                    voice_actor: if !actor_name.is_empty() && actor_name != char_name {
                        Some(actor_name)
                    } else {
                        None
                    },
                });
            }
        }

        let mut facts = Vec::new();
        if let Some(net) = studios.first() {
            facts.push(format!("Канал / Платформа: {net}"));
        }
        if let Some(rt) = show.get("averageRuntime").and_then(|x| x.as_i64()) {
            facts.push(format!("Средняя длительность серии: {rt} мин."));
        }

        Some(AnimeExtra {
            banner,
            studios,
            characters,
            facts,
        })
    }

    /// Fetches movie actor portraits in parallel via Wikipedia REST Summary API (100% free, no key!)
    pub async fn fetch_actor_portraits(&self, names: &[String]) -> Vec<CharacterInfo> {
        let mut futures = Vec::new();
        for name in names.iter().take(10) {
            let client = self.http.clone();
            let n = name.clone();
            futures.push(async move {
                let encoded: String = url::form_urlencoded::byte_serialize(n.replace(' ', "_").as_bytes()).collect();
                let is_cyrillic = n.chars().any(|c| ('А'..='я').contains(&c) || c == 'ё' || c == 'Ё');
                let host = if is_cyrillic { "ru.wikipedia.org" } else { "en.wikipedia.org" };
                let url = format!("https://{host}/api/rest_v1/page/summary/{encoded}");
                let img = match client
                    .get(&url)
                    .timeout(Duration::from_secs(4))
                    .send()
                    .await
                {
                    Ok(r) if r.status().is_success() => r
                        .json::<Value>()
                        .await
                        .ok()
                        .and_then(|v| {
                            v.get("thumbnail")
                                .and_then(|t| t.get("source"))
                                .and_then(|s| s.as_str())
                                .map(|s| s.to_string())
                        }),
                    _ => None,
                };
                CharacterInfo {
                    name: n,
                    native_name: None,
                    role: "Актёр".into(),
                    image: img,
                    voice_actor: None,
                }
            });
        }
        futures_util::future::join_all(futures).await
    }

    pub async fn show_card(&self, tvm_id: i64) -> Option<AnimeCard> {
        let resp = self
            .http
            .get(format!("{TVMAZE_BASE}/shows/{tvm_id}"))
            .timeout(Duration::from_millis(3000))
            .send()
            .await
            .ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let val: Value = resp.json().await.ok()?;
        show_to_card(&val)
    }

    /// Real 7-day TV series airing calendar (Netflix, HBO, Apple TV+, Prime, AMC, etc.)
    pub async fn schedule_week(&self) -> Vec<ScheduleDay> {
        let today = Local::now().date_naive();
        let weekday_names = [
            "Понедельник",
            "Вторник",
            "Среда",
            "Четверг",
            "Пятница",
            "Суббота",
            "Воскресенье",
        ];

        // Fetch 7 days (Mon..Sun of current week) in parallel — 1 fast endpoint per day!
        let mon_offset = today.weekday().num_days_from_monday() as i64;
        let monday = today - ChronoDuration::days(mon_offset);

        let mut day_futs = Vec::new();
        for d in 0..7i64 {
            let date = monday + ChronoDuration::days(d);
            let date_str = date.format("%Y-%m-%d").to_string();
            let day_num = (d + 1) as i32;
            let day_name = weekday_names[d as usize].to_string();
            let client = self.http.clone();

            day_futs.push(async move {
                let mut map: BTreeMap<String, AnimeCard> = BTreeMap::new();
                if let Ok(resp) = client
                    .get(format!("{TVMAZE_BASE}/schedule/web"))
                    .query(&[("date", date_str.as_str())])
                    .timeout(Duration::from_millis(3800))
                    .send()
                    .await
                {
                    if resp.status().is_success() {
                        if let Ok(arr) = resp.json::<Vec<Value>>().await {
                            for ep in arr {
                                let show = ep
                                    .get("_embedded")
                                    .and_then(|e| e.get("show"))
                                    .or_else(|| ep.get("show"));
                                let Some(show_val) = show else {
                                    continue;
                                };
                                let Some(mut card) = show_to_card(show_val) else {
                                    continue;
                                };
                                if card.poster.is_empty() {
                                    continue;
                                }
                                if card.imdb_id.is_none() && card.rating.is_none() {
                                    continue;
                                }
                                card.publish_day = Some(day_name.clone());
                                card.publish_day_num = Some(day_num);
                                card.next_episode = ep.get("number").and_then(|n| n.as_i64()).map(|n| n as i32);
                                card.airing_at = ep
                                    .get("airstamp")
                                    .and_then(|s| s.as_str())
                                    .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                                    .map(|dt| dt.timestamp());
                                map.entry(card.id.clone()).or_insert(card);
                            }
                        }
                    }
                }
                let mut items: Vec<AnimeCard> = map.into_values().collect();
                items.sort_by(|a, b| {
                    let ra = a.rating.unwrap_or(0.0);
                    let rb = b.rating.unwrap_or(0.0);
                    rb.partial_cmp(&ra).unwrap_or(std::cmp::Ordering::Equal)
                });
                items.truncate(24);
                ScheduleDay {
                    day_num,
                    day_name,
                    items,
                }
            });
        }

        futures_util::future::join_all(day_futs).await
    }
}
