use std::collections::BTreeMap;
use std::time::Duration;

use serde_json::Value;

use crate::models::{
    AnimeCard, AnimeDetails, CharacterInfo, EpisodeInfo, TranslationOption, VoiceMember,
};

const ALLOHA_BASE: &str = "https://api.apbugall.org/";
const ALLOHA_TOKEN: &str = "04941a9a3ca3ac16e2b4327347bbc1";

#[derive(Clone)]
pub struct AllohaClient {
    http: reqwest::Client,
}

fn vs(v: &Value, key: &str) -> Option<String> {
    match v.get(key) {
        Some(Value::String(s)) if !s.trim().is_empty() => Some(s.trim().to_string()),
        Some(Value::Number(n)) => Some(n.to_string()),
        _ => None,
    }
}

fn vf(v: &Value, key: &str) -> Option<f64> {
    match v.get(key) {
        Some(Value::Number(n)) => n.as_f64().filter(|&x| x > 0.0),
        Some(Value::String(s)) => s.trim().replace(',', ".").parse::<f64>().ok().filter(|&x| x > 0.0),
        _ => None,
    }
}

fn vi64(v: &Value, key: &str) -> Option<i64> {
    match v.get(key) {
        Some(Value::Number(n)) => n.as_i64().filter(|&x| x > 0),
        Some(Value::String(s)) => s.trim().parse::<i64>().ok().filter(|&x| x > 0),
        _ => None,
    }
}

fn split_csv(raw: Option<String>) -> Vec<String> {
    raw.unwrap_or_default()
        .split(',')
        .map(|s| {
            let t = s.trim();
            let mut chars = t.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            }
        })
        .filter(|s| !s.is_empty())
        .collect()
}

fn normalize_imdb(raw: Option<String>) -> Option<String> {
    let s = raw?.trim().to_string();
    if s.is_empty() || s == "0" {
        return None;
    }
    if s.starts_with("tt") {
        Some(s)
    } else if s.chars().all(|c| c.is_ascii_digit()) {
        Some(format!("tt{:0>7}", s))
    } else {
        None
    }
}

fn parse_duration_min(raw: Option<String>) -> Option<i32> {
    let s = raw?;
    if let Some((h, m)) = s.split_once(':') {
        let hh = h.trim().parse::<i32>().unwrap_or(0);
        let mm = m.trim().parse::<i32>().unwrap_or(0);
        let total = hh * 60 + mm;
        return if total > 0 { Some(total) } else { None };
    }
    s.trim().parse::<i32>().ok().filter(|&m| m > 0)
}

fn is_series(v: &Value) -> bool {
    let cat = vi64(v, "category").unwrap_or(1);
    cat == 2 || cat == 5 || v.get("seasons").and_then(|s| s.as_object()).is_some()
}

pub fn parse_alloha_card(v: &Value) -> Option<AnimeCard> {
    let title = vs(v, "name").or_else(|| vs(v, "original_name"))?;
    let title_en = vs(v, "original_name").filter(|s| s.to_lowercase() != title.to_lowercase());
    let imdb_id = normalize_imdb(vs(v, "id_imdb"));
    let kp_id = vi64(v, "id_kp");
    let tmdb_id = vi64(v, "id_tmdb");
    let token_movie = vs(v, "token_movie").unwrap_or_default();

    let id = if let Some(ref im) = imdb_id {
        im.clone()
    } else if let Some(kp) = kp_id {
        format!("kp:{kp}")
    } else if !token_movie.is_empty() {
        format!("alloha:{token_movie}")
    } else {
        return None;
    };

    let cat = vi64(v, "category").unwrap_or(0);
    let cat_str = vs(v, "category").unwrap_or_default().to_lowercase();
    let kind = if cat == 2 || cat_str.contains("сериал") && !cat_str.contains("мульт") {
        "Сериал".into()
    } else if cat == 5 || cat_str.contains("мультсериал") {
        "Мультсериал".into()
    } else if cat == 3 || cat_str.contains("мульт") {
        "Мультфильм".into()
    } else {
        "Фильм".into()
    };
    let series = is_series(v) || kind == "Сериал" || kind == "Мультсериал";
    let kp_r = vf(v, "rating_kp");
    let imdb_r = vf(v, "rating_imdb");
    let rating = imdb_r.or(kp_r);
    let genres = split_csv(vs(v, "genre"));
    let countries = split_csv(vs(v, "country"));
    let age = vi64(v, "age_restrictions").map(|a| format!("{a}+"));

    let total_eps = v.get("seasons").and_then(|s| s.as_object()).map(|sm| {
        sm.values()
            .filter_map(|sv| sv.get("episodes").and_then(|e| e.as_object()).map(|em| em.len() as i32))
            .sum::<i32>()
    }).filter(|&n| n > 0);

    Some(AnimeCard {
        id,
        aniliberty_id: None,
        shikimori_id: kp_id,
        mal_id: None,
        imdb_id,
        kinopoisk_id: kp_id,
        tmdb_id,
        title,
        title_en,
        poster: vs(v, "poster").unwrap_or_default(),
        year: vi64(v, "year").map(|y| y as i32),
        kind,
        status: if series { "Сериал".into() } else { "Вышел".into() },
        is_ongoing: false,
        rating,
        shikimori_rating: kp_r,
        kinopoisk_rating: kp_r,
        episodes_total: if series { total_eps } else { Some(1) },
        episodes_aired: if series { total_eps } else { Some(1) },
        age_rating: age,
        genres,
        countries,
        description: vs(v, "description"),
        publish_day: None,
        publish_day_num: None,
        source: "alloha".into(),
        airing_at: None,
        next_episode: None,
    })
}

impl AllohaClient {
    pub fn new(http: reqwest::Client) -> Self {
        Self { http }
    }

    pub async fn lookup(
        &self,
        kp_id: Option<i64>,
        imdb_id: Option<&str>,
        tmdb_id: Option<i64>,
        name: Option<&str>,
    ) -> Option<Value> {
        let mut params = vec![("token", ALLOHA_TOKEN.to_string())];
        if let Some(tm) = tmdb_id {
            params.push(("tmdb", tm.to_string()));
        } else if let Some(kp) = kp_id {
            params.push(("kp", kp.to_string()));
        } else if let Some(im) = imdb_id {
            params.push(("imdb", im.to_string()));
        } else if let Some(n) = name.filter(|s| !s.trim().is_empty()) {
            params.push(("name", n.trim().to_string()));
        } else {
            return None;
        }

        let resp = self
            .http
            .get(ALLOHA_BASE)
            .query(&params)
            .timeout(Duration::from_millis(2800))
            .send()
            .await
            .ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let val: Value = resp.json().await.ok()?;
        if val.get("status").and_then(|s| s.as_str()) == Some("success") {
            let data = val.get("data")?.clone();
            if data.is_object() {
                return Some(data);
            }
        }
        None
    }

    pub async fn lookup_by_token(&self, token_movie: &str) -> Option<Value> {
        let resp = self
            .http
            .get(ALLOHA_BASE)
            .query(&[("token", ALLOHA_TOKEN), ("token_movie", token_movie)])
            .timeout(Duration::from_millis(2800))
            .send()
            .await
            .ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let val: Value = resp.json().await.ok()?;
        if val.get("status").and_then(|s| s.as_str()) == Some("success") {
            let data = val.get("data")?.clone();
            if data.is_object() {
                return Some(data);
            }
        }
        None
    }

    /// Smart cascading lookup: tries tmdb -> imdb -> kp -> exact name -> list=all title+year match so virtually every movie/series resolves!
    pub async fn lookup_smart(
        &self,
        tmdb_id: Option<i64>,
        kp_id: Option<i64>,
        imdb_id: Option<&str>,
        name: Option<&str>,
        orig_name: Option<&str>,
        year: Option<i32>,
        is_series: bool,
    ) -> Option<Value> {
        if let Some(tm) = tmdb_id {
            if let Some(v) = self.lookup(None, None, Some(tm), None).await {
                return Some(v);
            }
        }
        if let Some(im) = imdb_id {
            if let Some(v) = self.lookup(None, Some(im), None, None).await {
                return Some(v);
            }
        }
        if let Some(kp) = kp_id {
            if let Some(v) = self.lookup(Some(kp), None, None, None).await {
                return Some(v);
            }
        }
        for candidate_name in [name, orig_name].into_iter().flatten() {
            let q = candidate_name.trim();
            if q.len() < 2 {
                continue;
            }
            if let Some(v) = self.lookup(None, None, None, Some(q)).await {
                let v_year = v.get("year").and_then(|y| y.as_i64()).map(|y| y as i32);
                if year.is_none() || v_year == year || v_year.zip(year).map(|(a, b)| (a - b).abs() <= 1).unwrap_or(false) {
                    return Some(v);
                }
            }
            let hits = self.search_list(q).await;
            if !hits.is_empty() {
                let nq = q.to_lowercase().replace('ё', "е");
                let best = hits
                    .iter()
                    .find(|c| {
                        let c_ser = c.kind.contains("Сериал") || c.kind.contains("Мультсериал");
                        let same_kind = c_ser == is_series;
                        let same_year = year.map(|y| c.year.map(|cy| (cy - y).abs() <= 1).unwrap_or(false)).unwrap_or(true);
                        let ct = c.title.to_lowercase().replace('ё', "е");
                        same_kind && same_year && (ct == nq || ct.starts_with(&nq))
                    })
                    .or_else(|| {
                        hits.iter().find(|c| {
                            let c_ser = c.kind.contains("Сериал") || c.kind.contains("Мультсериал");
                            c_ser == is_series && year.map(|y| c.year.map(|cy| (cy - y).abs() <= 1).unwrap_or(false)).unwrap_or(true)
                        })
                    })
                    .or_else(|| hits.first());
                if let Some(b) = best {
                    if let Some(kp) = b.kinopoisk_id {
                        if let Some(v) = self.lookup(Some(kp), None, None, None).await {
                            return Some(v);
                        }
                    }
                    if let Some(ref im) = b.imdb_id {
                        if let Some(v) = self.lookup(None, Some(im), None, None).await {
                            return Some(v);
                        }
                    }
                    if let Some(tok) = b.id.strip_prefix("alloha:") {
                        if let Some(v) = self.lookup_by_token(tok).await {
                            return Some(v);
                        }
                    }
                }
            }
        }
        None
    }

    /// Full Russian + English substring search across Alloha's entire movie & series database (`?list=all&name=...`)!
    pub async fn search_list(&self, query: &str) -> Vec<AnimeCard> {
        let q = query.trim();
        if q.is_empty() {
            return vec![];
        }
        let resp = match self
            .http
            .get(ALLOHA_BASE)
            .query(&[("token", ALLOHA_TOKEN), ("list", "all"), ("name", q)])
            .timeout(Duration::from_millis(2400))
            .send()
            .await
        {
            Ok(r) if r.status().is_success() => r,
            _ => return vec![],
        };
        let Ok(val) = resp.json::<Value>().await else {
            return vec![];
        };
        let Some(arr) = val.get("data").and_then(|d| d.as_array()) else {
            return vec![];
        };
        arr.iter()
            .filter_map(|item| {
                let cat = vi64(item, "category").unwrap_or(1);
                if cat == 4 || cat == 6 {
                    return None;
                }
                let cat_str = vs(item, "category").unwrap_or_default().to_lowercase();
                if cat_str.contains("аниме") || cat_str.contains("anime") {
                    return None;
                }
                parse_alloha_card(item)
            })
            .collect()
    }

    pub async fn list_catalog(
        &self,
        list_type: &str, // "movie" | "serial"
        order: &str,     // "views" | "rating_kp" | "rating_imdb" | "year"
        page: u32,
    ) -> Vec<AnimeCard> {
        let resp = match self
            .http
            .get(ALLOHA_BASE)
            .query(&[
                ("token", ALLOHA_TOKEN),
                ("list", list_type),
                ("order", order),
                ("page", &page.max(1).to_string()),
            ])
            .timeout(Duration::from_secs(10))
            .send()
            .await
        {
            Ok(r) if r.status().is_success() => r,
            _ => return vec![],
        };
        let Ok(val) = resp.json::<Value>().await else {
            return vec![];
        };
        let Some(arr) = val.get("data").and_then(|d| d.as_array()) else {
            return vec![];
        };
        arr.iter()
            .filter_map(|item| {
                // Skip anime categories (category 4 = anime movie, 6 = anime series)
                let cat = vi64(item, "category").unwrap_or(1);
                if cat == 4 || cat == 6 {
                    return None;
                }
                parse_alloha_card(item)
            })
            .collect()
    }

    pub fn parse_details(&self, v: &Value) -> Option<AnimeDetails> {
        let card = parse_alloha_card(v)?;
        let directors = split_csv(vs(v, "directors"));
        let actors = split_csv(vs(v, "actors"));
        let producers = split_csv(vs(v, "producers"));

        let characters = actors
            .into_iter()
            .take(16)
            .map(|name| CharacterInfo {
                name,
                native_name: None,
                role: "Актёр".into(),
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
        for p in producers.iter().take(3) {
            voice_team.push(VoiceMember {
                nickname: p.clone(),
                role: "Продюсер".into(),
            });
        }

        let mut facts = Vec::new();
        if let Some(tag) = vs(v, "tagline") {
            facts.push(format!("Слоган: «{tag}»"));
        }
        if let Some(mpaa) = vs(v, "rating_mpaa") {
            facts.push(format!("Возрастной рейтинг MPAA: {mpaa}"));
        }
        if v.get("uhd").and_then(|u| u.as_bool()).unwrap_or(false) {
            facts.push("Доступно в 4K Ultra HD качестве".into());
        }

        let translations = self.translations_from_raw(v);
        let episodes = translations
            .first()
            .map(|t| t.episodes.clone())
            .unwrap_or_default();

        Some(AnimeDetails {
            banner: card.imdb_id.as_ref().map(|im| {
                format!("https://images.metahub.space/background/medium/{im}/img")
            }),
            studios: card.countries.clone(),
            facts,
            characters,
            voice_team,
            franchises: vec![],
            episodes,
            average_duration: parse_duration_min(vs(v, "time")),
            season: vs(v, "premiere"),
            slogan: vs(v, "tagline"),
            budget: None,
            box_office: None,
            directors,
            trailer_url: vs(v, "iframe_trailer"),
            card,
        })
    }

    /// Extracts EVERY Russian & Original voiceover from Alloha as separate selectable TranslationOptions!
    pub fn translations_from_raw(&self, v: &Value) -> Vec<TranslationOption> {
        let token_movie = vs(v, "token_movie").unwrap_or_else(|| "item".into());
        let uhd_global = v.get("uhd").and_then(|x| x.as_bool()).unwrap_or(false);
        let default_q = if uhd_global {
            "4K UHD".to_string()
        } else {
            vs(v, "quality").unwrap_or_else(|| "1080p HD".into())
        };

        let mut out: Vec<TranslationOption> = Vec::new();

        // CASE 1: Series with per-episode per-translation map
        if let Some(seasons_obj) = v.get("seasons").and_then(|s| s.as_object()) {
            let mut sorted_seasons: Vec<(i32, &Value)> = seasons_obj
                .iter()
                .map(|(k, sv)| (k.parse::<i32>().unwrap_or(1), sv))
                .collect();
            sorted_seasons.sort_by_key(|(sn, _)| *sn);
            let multi_season = sorted_seasons.len() > 1;

            // Map: translation_id -> (name, is_uhd, quality, Vec<(season, ep, iframe)>)
            let mut by_tr: BTreeMap<String, (String, bool, String, Vec<(i32, i32, String)>)> =
                BTreeMap::new();
            let mut all_default_eps: Vec<(i32, i32, String)> = Vec::new();

            for (sn, season_val) in &sorted_seasons {
                if let Some(eps_obj) = season_val.get("episodes").and_then(|e| e.as_object()) {
                    let mut sorted_eps: Vec<(i32, &Value)> = eps_obj
                        .iter()
                        .map(|(k, ev)| (k.parse::<i32>().unwrap_or(1), ev))
                        .collect();
                    sorted_eps.sort_by_key(|(en, _)| *en);

                    for (en, ep_val) in sorted_eps {
                        if let Some(ep_iframe) = vs(ep_val, "iframe") {
                            all_default_eps.push((*sn, en, ep_iframe));
                        }
                        if let Some(tr_obj) = ep_val.get("translation").and_then(|t| t.as_object()) {
                            for (tid, tv) in tr_obj {
                                let Some(iframe) = vs(tv, "iframe") else {
                                    continue;
                                };
                                let tname = vs(tv, "translation").unwrap_or_else(|| format!("Озвучка #{tid}"));
                                let is_uhd = tv.get("uhd").and_then(|x| x.as_bool()).unwrap_or(uhd_global);
                                let q = if is_uhd {
                                    "4K UHD".to_string()
                                } else {
                                    vs(tv, "quality").unwrap_or_else(|| default_q.clone())
                                };
                                let entry = by_tr
                                    .entry(tid.clone())
                                    .or_insert_with(|| (tname, is_uhd, q, Vec::new()));
                                entry.3.push((*sn, en, iframe));
                            }
                        }
                    }
                }
            }

            // Build TranslationOptions per voiceover
            for (tid, (tname, is_uhd, q, ep_rows)) in by_tr {
                if ep_rows.is_empty() {
                    continue;
                }
                let episodes: Vec<EpisodeInfo> = ep_rows
                    .into_iter()
                    .enumerate()
                    .map(|(idx, (sn, en, iframe))| EpisodeInfo {
                        number: (idx + 1) as f64,
                        title: if multi_season {
                            format!("Сезон {sn} · Серия {en}")
                        } else {
                            format!("Серия {en}")
                        },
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
                        embed_url: Some(iframe),
                    })
                    .collect();
                let first_embed = episodes.first().and_then(|e| e.embed_url.clone());
                let kind = if tname.to_lowercase().contains("субтитр") {
                    "subtitles"
                } else {
                    "voice"
                };
                out.push(TranslationOption {
                    id: format!("alloha:{token_movie}:{tid}"),
                    provider: "alloha".into(),
                    title: if is_uhd {
                        format!("Alloha 4K · {tname}")
                    } else {
                        format!("Alloha · {tname}")
                    },
                    kind: kind.into(),
                    quality: q,
                    episodes_count: episodes.len() as i32,
                    embed_url: first_embed,
                    episodes,
                });
            }

            // Sort voiceovers: Дубляж / Кубик / LostFilm / HDRezka / RHS / most episodes first!
            out.sort_by(|a, b| {
                let rank = |t: &TranslationOption| -> i32 {
                    let l = t.title.to_lowercase();
                    let bonus = if l.contains("дублирован") || l.contains("дубляж") {
                        50
                    } else if l.contains("кубик") || l.contains("lostfilm") || l.contains("hdrezka") || l.contains("red head") {
                        40
                    } else if l.contains("многоголос") || l.contains("newstudio") || l.contains("jaskier") {
                        30
                    } else if l.contains("оригинал") || l.contains("субтитр") {
                        10
                    } else {
                        20
                    };
                    t.episodes_count * 100 + bonus
                };
                rank(b).cmp(&rank(a))
            });

            // Fallback unified option if seasons had episodes without separate translation map
            if out.is_empty() && !all_default_eps.is_empty() {
                let episodes: Vec<EpisodeInfo> = all_default_eps
                    .into_iter()
                    .enumerate()
                    .map(|(idx, (sn, en, iframe))| EpisodeInfo {
                        number: (idx + 1) as f64,
                        title: if multi_season {
                            format!("Сезон {sn} · Серия {en}")
                        } else {
                            format!("Серия {en}")
                        },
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
                        embed_url: Some(iframe),
                    })
                    .collect();
                let first_embed = episodes.first().and_then(|e| e.embed_url.clone());
                out.push(TranslationOption {
                    id: format!("alloha:{token_movie}:default"),
                    provider: "alloha".into(),
                    title: "Alloha · Все озвучки".into(),
                    kind: "multi".into(),
                    quality: default_q.clone(),
                    episodes_count: episodes.len() as i32,
                    embed_url: first_embed,
                    episodes,
                });
            }

            return out;
        }

        // CASE 2: Movie with `translation_iframe` map
        let movie_name = vs(v, "name").unwrap_or_else(|| "Фильм".into());
        let dur_sec = parse_duration_min(vs(v, "time")).map(|m| (m as i64) * 60);
        if let Some(ti_obj) = v.get("translation_iframe").and_then(|t| t.as_object()) {
            for (tid, tv) in ti_obj {
                let Some(iframe) = vs(tv, "iframe") else {
                    continue;
                };
                let tname = vs(tv, "name").unwrap_or_else(|| format!("Озвучка #{tid}"));
                let is_uhd = tv.get("uhd").and_then(|x| x.as_bool()).unwrap_or(uhd_global);
                let q = if is_uhd {
                    "4K UHD".to_string()
                } else {
                    vs(tv, "quality").unwrap_or_else(|| default_q.clone())
                };
                let kind = if tname.to_lowercase().contains("субтитр") {
                    "subtitles"
                } else {
                    "voice"
                };
                out.push(TranslationOption {
                    id: format!("alloha:{token_movie}:{tid}"),
                    provider: "alloha".into(),
                    title: if is_uhd {
                        format!("Alloha 4K · {tname}")
                    } else {
                        format!("Alloha · {tname}")
                    },
                    kind: kind.into(),
                    quality: q,
                    episodes_count: 1,
                    embed_url: Some(iframe.clone()),
                    episodes: vec![EpisodeInfo {
                        number: 1.0,
                        title: movie_name.clone(),
                        preview: None,
                        duration: dur_sec,
                        opening: None,
                        ending: None,
                        hls_480: None,
                        hls_720: None,
                        hls_1080: None,
                        hls_4k: None,
                        mp4_480: None,
                        mp4_720: None,
                        embed_url: Some(iframe),
                    }],
                });
            }
            out.sort_by(|a, b| {
                let rank = |t: &TranslationOption| -> i32 {
                    let l = t.title.to_lowercase();
                    if l.contains("дублирован") || l.contains("дубляж") {
                        50
                    } else if l.contains("red head") || l.contains("hdrezka") || l.contains("кубик") || l.contains("профессионал") {
                        40
                    } else if l.contains("субтитр") || l.contains("оригинал") {
                        10
                    } else {
                        25
                    }
                };
                rank(b).cmp(&rank(a))
            });
        }

        if out.is_empty() {
            if let Some(iframe) = vs(v, "iframe") {
                out.push(TranslationOption {
                    id: format!("alloha:{token_movie}:main"),
                    provider: "alloha".into(),
                    title: if uhd_global {
                        "Alloha 4K · Все озвучки".into()
                    } else {
                        "Alloha · Все озвучки".into()
                    },
                    kind: "multi".into(),
                    quality: default_q,
                    episodes_count: 1,
                    embed_url: Some(iframe.clone()),
                    episodes: vec![EpisodeInfo {
                        number: 1.0,
                        title: movie_name,
                        preview: None,
                        duration: dur_sec,
                        opening: None,
                        ending: None,
                        hls_480: None,
                        hls_720: None,
                        hls_1080: None,
                        hls_4k: None,
                        mp4_480: None,
                        mp4_720: None,
                        embed_url: Some(iframe),
                    }],
                });
            }
        }

        out
    }
}
