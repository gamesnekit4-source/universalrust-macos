use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

use serde::Deserialize;
use serde_json::Value;

use crate::error::{AppError, AppResult};
use crate::models::{
    AnimeCard, AnimeDetails, CharacterInfo, EpisodeInfo, FranchiseItem, TranslationOption,
    VoiceMember,
};

const COLLAPS_BASE: &str = "https://api.bhcesh.me";
const COLLAPS_TOKEN: &str = "4c250f7ac0a8c8a658c789186b9a58a5";

#[derive(Clone)]
pub struct CollapsClient {
    http: reqwest::Client,
}

#[derive(Debug, Deserialize)]
struct CollapsListResp {
    #[serde(default)]
    total: u32,
    #[serde(default)]
    results: Vec<Value>,
}

fn val_str(v: &Value, key: &str) -> Option<String> {
    match v.get(key) {
        Some(Value::String(s)) if !s.trim().is_empty() => Some(s.trim().to_string()),
        Some(Value::Number(n)) => Some(n.to_string()),
        _ => None,
    }
}

fn val_f64(v: &Value, key: &str) -> Option<f64> {
    match v.get(key) {
        Some(Value::Number(n)) => n.as_f64().filter(|&x| x > 0.0),
        Some(Value::String(s)) => s.trim().replace(',', ".").parse::<f64>().ok().filter(|&x| x > 0.0),
        _ => None,
    }
}

fn val_i64(v: &Value, key: &str) -> Option<i64> {
    match v.get(key) {
        Some(Value::Number(n)) => n.as_i64().filter(|&x| x > 0),
        Some(Value::String(s)) => s
            .trim()
            .trim_start_matches("tt")
            .parse::<i64>()
            .ok()
            .filter(|&x| x > 0),
        _ => None,
    }
}

fn val_i32(v: &Value, key: &str) -> Option<i32> {
    val_i64(v, key).and_then(|x| i32::try_from(x).ok())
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

fn map_values_list(v: &Value, key: &str) -> Vec<String> {
    match v.get(key) {
        Some(Value::Object(map)) => map
            .values()
            .filter_map(|x| x.as_str().map(|s| s.trim().to_string()))
            .filter(|s| !s.is_empty())
            .collect(),
        Some(Value::Array(arr)) => arr
            .iter()
            .filter_map(|x| x.as_str().map(|s| s.trim().to_string()))
            .filter(|s| !s.is_empty())
            .collect(),
        _ => vec![],
    }
}

fn parse_duration_mins(raw: Option<String>) -> Option<i32> {
    let s = raw?;
    let digits: String = s.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse::<i32>().ok().filter(|&m| m > 0)
}

fn is_series_type(t: &str) -> bool {
    matches!(t, "series" | "serials" | "serial" | "tv" | "multserial" | "multserials")
}

fn kind_label(t: &str, genres: &[String]) -> String {
    let is_cart = genres.iter().any(|g| g.to_lowercase().contains("мульт"));
    if is_series_type(t) {
        if is_cart {
            "Мультсериал".into()
        } else {
            "Сериал".into()
        }
    } else if is_cart {
        "Мультфильм".into()
    } else {
        "Фильм".into()
    }
}

fn clean_genres(raw: Vec<String>) -> Vec<String> {
    raw.into_iter()
        .filter(|g| !matches!(g.as_str(), "Зарубежный" | "Русский" | "Блокбастер"))
        .collect()
}

pub fn make_canonical_id(imdb: &Option<String>, kp: Option<i64>, col_id: i64) -> String {
    if let Some(ref im) = imdb {
        return im.clone();
    }
    if let Some(k) = kp {
        return format!("kp:{k}");
    }
    format!("col:{col_id}")
}

fn parse_card(v: &Value) -> Option<AnimeCard> {
    let col_id = val_i64(v, "id")?;
    let title = val_str(v, "name").or_else(|| val_str(v, "origin_name"))?;
    let title_en = val_str(v, "origin_name")
        .or_else(|| val_str(v, "name_eng"))
        .filter(|s| s.to_lowercase() != title.to_lowercase());
    let imdb_id = normalize_imdb(val_str(v, "imdb_id"));
    let kp_id = val_i64(v, "kinopoisk_id");
    let raw_type = val_str(v, "type").unwrap_or_else(|| "film".into());
    let raw_genres = map_values_list(v, "genre");
    let kind = kind_label(&raw_type, &raw_genres);
    let genres = clean_genres(raw_genres);
    let countries = map_values_list(v, "country");
    let imdb_r = val_f64(v, "imdb");
    let kp_r = val_f64(v, "kinopoisk");
    let rating = imdb_r.or(kp_r);
    let serial_status = val_str(v, "serial_status").unwrap_or_default();
    let is_ongoing = serial_status == "online" || serial_status == "ongoing";
    let status = if !is_series_type(&raw_type) {
        "Вышел".into()
    } else if is_ongoing {
        "Идёт показ".into()
    } else {
        "Завершён".into()
    };

    let eps_count: Option<i32> = v.get("seasons").and_then(|s| s.as_array()).map(|seasons| {
        seasons
            .iter()
            .filter_map(|s| s.get("episodes").and_then(|e| e.as_array()).map(|a| a.len() as i32))
            .sum()
    }).filter(|&n| n > 0);

    let poster = val_str(v, "poster").unwrap_or_default();
    let id = make_canonical_id(&imdb_id, kp_id, col_id);

    Some(AnimeCard {
        id,
        aniliberty_id: Some(col_id),
        shikimori_id: kp_id,
        mal_id: None,
        imdb_id,
        kinopoisk_id: kp_id,
        tmdb_id: None,
        title,
        title_en,
        poster,
        year: val_i32(v, "year"),
        kind,
        status,
        is_ongoing,
        rating,
        shikimori_rating: kp_r,
        kinopoisk_rating: kp_r,
        episodes_total: if is_series_type(&raw_type) { eps_count } else { Some(1) },
        episodes_aired: if is_series_type(&raw_type) { eps_count } else { Some(1) },
        age_rating: val_str(v, "age"),
        genres,
        countries,
        description: val_str(v, "description"),
        publish_day: None,
        publish_day_num: None,
        source: "collaps".into(),
        airing_at: None,
        next_episode: None,
    })
}

fn parse_episodes_from_value(v: &Value, mirror_host: Option<&str>) -> Vec<EpisodeInfo> {
    let rewrite = |u: String| -> String {
        if let Some(mh) = mirror_host {
            if let Ok(mut parsed) = url::Url::parse(&u) {
                let _ = parsed.set_host(Some(mh));
                return parsed.to_string();
            }
        }
        u
    };

    let mut eps = Vec::new();
    if let Some(seasons) = v.get("seasons").and_then(|s| s.as_array()) {
        let mut sorted: Vec<(i32, &Value)> = seasons
            .iter()
            .map(|s| (val_i32(s, "season").unwrap_or(1), s))
            .collect();
        sorted.sort_by_key(|(sn, _)| *sn);
        let multi = sorted.len() > 1;
        let mut seq = 0i32;

        for (sn, season) in sorted {
            if let Some(ep_arr) = season.get("episodes").and_then(|e| e.as_array()) {
                let mut ep_list: Vec<(i32, &Value)> = ep_arr
                    .iter()
                    .map(|e| (val_i32(e, "episode").unwrap_or(1), e))
                    .collect();
                ep_list.sort_by_key(|(en, _)| *en);

                for (en, ep) in ep_list {
                    seq += 1;
                    let url = match val_str(ep, "iframe_url") {
                        Some(u) => rewrite(u),
                        None => continue,
                    };
                    let raw_name = val_str(ep, "name")
                        .filter(|n| !n.is_empty() && n != &en.to_string());
                    let title = if multi {
                        match raw_name {
                            Some(n) => format!("С{sn} · С{en} — {n}"),
                            None => format!("Сезон {sn} · Серия {en}"),
                        }
                    } else {
                        match raw_name {
                            Some(n) => format!("Серия {en} — {n}"),
                            None => format!("Серия {en}"),
                        }
                    };
                    eps.push(EpisodeInfo {
                        number: seq as f64,
                        title,
                        preview: val_str(ep, "iframe_poster"),
                        duration: None,
                        opening: None,
                        ending: None,
                        hls_480: None,
                        hls_720: None,
                        hls_1080: None,
                        hls_4k: None,
                        mp4_480: None,
                        mp4_720: None,
                        embed_url: Some(url),
                    });
                }
            }
        }
    }

    if eps.is_empty() {
        if let Some(iframe) = val_str(v, "iframe_url") {
            let title = val_str(v, "name").unwrap_or_else(|| "Смотреть".into());
            eps.push(EpisodeInfo {
                number: 1.0,
                title,
                preview: val_str(v, "iframe_poster"),
                duration: parse_duration_mins(val_str(v, "time")).map(|m| (m as i64) * 60),
                opening: None,
                ending: None,
                hls_480: None,
                hls_720: None,
                hls_1080: None,
                hls_4k: None,
                mp4_480: None,
                mp4_720: None,
                embed_url: Some(rewrite(iframe)),
            });
        }
    }

    eps
}

impl CollapsClient {
    pub fn new(http: reqwest::Client) -> Self {
        Self { http }
    }

    pub async fn list(
        &self,
        kind: Option<&str>,
        genre: Option<&str>,
        year: Option<i32>,
        page: u32,
        limit: u32,
    ) -> AppResult<(u32, Vec<AnimeCard>)> {
        let mut params = vec![
            ("token", COLLAPS_TOKEN.to_string()),
            ("page", page.max(1).to_string()),
            ("limit", limit.clamp(6, 50).to_string()),
        ];
        if let Some(k) = kind {
            match k {
                "MOVIE" | "CARTOON" | "films" => params.push(("type", "films".into())),
                "SERIES" | "MINI" | "CARTOON_SERIES" | "serials" => {
                    params.push(("type", "serials".into()))
                }
                _ => {}
            }
        }
        if let Some(y) = year {
            params.push(("year", y.to_string()));
        }
        if let Some(g) = genre {
            params.push(("genre", g.to_string()));
        }

        let resp: CollapsListResp = self
            .http
            .get(format!("{COLLAPS_BASE}/list"))
            .query(&params)
            .timeout(Duration::from_millis(3800))
            .send()
            .await
            .map_err(|e| AppError::Upstream(format!("Collaps list: {e}")))?
            .json()
            .await
            .map_err(|e| AppError::Upstream(format!("Collaps parse: {e}")))?;

        let items = resp.results.iter().filter_map(parse_card).collect();
        Ok((resp.total, items))
    }

    pub async fn search(&self, query: &str, limit: u32) -> AppResult<Vec<AnimeCard>> {
        let q = query.trim();
        if q.is_empty() {
            return Ok(vec![]);
        }
        let mut params = vec![
            ("token", COLLAPS_TOKEN.to_string()),
            ("limit", limit.clamp(5, 50).to_string()),
        ];
        if q.starts_with("tt") && q[2..].chars().all(|c| c.is_ascii_digit()) {
            params.push(("imdb_id", q.trim_start_matches("tt").to_string()));
        } else if q.chars().all(|c| c.is_ascii_digit()) && q.len() >= 3 {
            params.push(("kinopoisk_id", q.to_string()));
        } else {
            params.push(("name", q.to_string()));
        }

        let resp: CollapsListResp = self
            .http
            .get(format!("{COLLAPS_BASE}/list"))
            .query(&params)
            .timeout(Duration::from_millis(3500))
            .send()
            .await
            .map_err(|e| AppError::Upstream(format!("Collaps search: {e}")))?
            .json()
            .await
            .map_err(|e| AppError::Upstream(format!("Collaps search parse: {e}")))?;

        Ok(resp.results.iter().filter_map(parse_card).collect())
    }

    pub async fn details_raw(
        &self,
        col_id: Option<i64>,
        kp_id: Option<i64>,
        imdb_id: Option<&str>,
    ) -> Option<Value> {
        let mut params = vec![("token", COLLAPS_TOKEN.to_string())];
        if let Some(id) = col_id {
            params.push(("id", id.to_string()));
        } else if let Some(kp) = kp_id {
            params.push(("kinopoisk_id", kp.to_string()));
        } else if let Some(im) = imdb_id {
            let digits = im.trim_start_matches("tt");
            if digits.is_empty() {
                return None;
            }
            params.push(("imdb_id", digits.to_string()));
        } else {
            return None;
        }

        let resp = self
            .http
            .get(format!("{COLLAPS_BASE}/franchise/details"))
            .query(&params)
            .timeout(Duration::from_millis(4500))
            .send()
            .await
            .ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let val: Value = resp.json().await.ok()?;
        if val.get("id").is_some() {
            Some(val)
        } else {
            None
        }
    }

    /// Cascading lookup: tries col_id -> kp_id -> imdb_id -> title/orig_name + kind + year search so Collaps FHD always resolves accurately!
    pub async fn details_smart(
        &self,
        col_id: Option<i64>,
        kp_id: Option<i64>,
        imdb_id: Option<&str>,
        title: Option<&str>,
        orig_name: Option<&str>,
        year: Option<i32>,
        is_series: bool,
    ) -> Option<Value> {
        if col_id.is_some() {
            if let Some(v) = self.details_raw(col_id, None, None).await {
                return Some(v);
            }
        }
        if kp_id.is_some() {
            if let Some(v) = self.details_raw(None, kp_id, None).await {
                return Some(v);
            }
        }
        if imdb_id.is_some() {
            if let Some(v) = self.details_raw(None, None, imdb_id).await {
                return Some(v);
            }
        }
        for candidate in [title, orig_name].into_iter().flatten() {
            let t = candidate.trim();
            if t.len() < 2 {
                continue;
            }
            if let Ok(list) = self.search(t, 24).await {
                if list.is_empty() {
                    continue;
                }
                let norm = t.to_lowercase().replace('ё', "е");
                let matches_kind = |c: &AnimeCard| {
                    let cs = c.kind.contains("Сериал") || c.kind.contains("Мультсериал");
                    cs == is_series
                };
                let matches_year = |c: &AnimeCard| {
                    year.map(|y| c.year.map(|cy| (cy - y).abs() <= 1).unwrap_or(false))
                        .unwrap_or(true)
                };
                let best = list
                    .iter()
                    .find(|c| {
                        let ct = c.title.to_lowercase().replace('ё', "е");
                        let cen = c
                            .title_en
                            .as_deref()
                            .unwrap_or("")
                            .to_lowercase()
                            .replace('ё', "е");
                        matches_kind(c)
                            && matches_year(c)
                            && (ct == norm || cen == norm || ct.starts_with(&norm) || cen.starts_with(&norm))
                    })
                    .or_else(|| list.iter().find(|c| matches_kind(c) && matches_year(c)))
                    .or_else(|| list.iter().find(|c| matches_kind(c)))
                    .or_else(|| list.first());
                if let Some(found) = best {
                    if let Some(cid) = found.aniliberty_id {
                        if let Some(v) = self.details_raw(Some(cid), None, None).await {
                            return Some(v);
                        }
                    }
                }
            }
        }
        None
    }

    pub fn parse_details(&self, v: &Value) -> Option<AnimeDetails> {
        let card = parse_card(v)?;
        let directors = map_values_list(v, "director");
        let writers = map_values_list(v, "screenwriter");
        let composers = map_values_list(v, "composer");
        let actors = map_values_list(v, "actors");
        let actors_dubl = map_values_list(v, "actors_dubl");
        let trivia = map_values_list(v, "trivia");
        let collections = map_values_list(v, "collection");

        let mut facts = Vec::new();
        if let Some(slogan) = val_str(v, "slogan") {
            facts.push(format!("Слоган: {slogan}"));
        }
        if let Some(b) = val_str(v, "budget") {
            facts.push(format!("Бюджет: {b}"));
        }
        if let Some(fw) = val_str(v, "fees_world") {
            facts.push(format!("Сборы в мире: {fw}"));
        }
        if let Some(fr) = val_str(v, "fees_rus") {
            facts.push(format!("Сборы в РФ: {fr}"));
        }
        if !collections.is_empty() {
            facts.push(format!("Подборки: {}", collections.join(", ")));
        }
        for t in trivia.into_iter().take(12) {
            facts.push(t);
        }

        let mut characters: Vec<CharacterInfo> = actors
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
        if characters.is_empty() {
            for d in directors.iter().take(4) {
                characters.push(CharacterInfo {
                    name: d.clone(),
                    native_name: None,
                    role: "Режиссёр".into(),
                    image: None,
                    voice_actor: None,
                });
            }
        }

        let mut voice_team: Vec<VoiceMember> = Vec::new();
        for d in directors.iter().take(3) {
            voice_team.push(VoiceMember {
                nickname: d.clone(),
                role: "Режиссёр".into(),
            });
        }
        for w in writers.iter().take(2) {
            voice_team.push(VoiceMember {
                nickname: w.clone(),
                role: "Сценарист".into(),
            });
        }
        for c in composers.iter().take(2) {
            voice_team.push(VoiceMember {
                nickname: c.clone(),
                role: "Композитор".into(),
            });
        }
        for a in actors_dubl.into_iter().take(8) {
            voice_team.push(VoiceMember {
                nickname: a,
                role: "Дубляж".into(),
            });
        }

        let mut franchises = Vec::new();
        if let Some(parts) = v.get("parts").and_then(|p| p.as_array()) {
            for p in parts.iter().take(12) {
                if let (Some(pid), Some(pname)) = (val_i64(p, "id"), val_str(p, "name")) {
                    let p_imdb = normalize_imdb(val_str(p, "imdb_id"));
                    let p_kp = val_i64(p, "kinopoisk_id");
                    franchises.push(FranchiseItem {
                        id: make_canonical_id(&p_imdb, p_kp, pid),
                        name: pname,
                    });
                }
            }
        }

        let episodes = parse_episodes_from_value(v, None);
        let avg_dur = parse_duration_mins(val_str(v, "time"));
        let trailer_url = val_str(v, "trailer").or_else(|| {
            v.get("trailers")
                .and_then(|t| t.as_array())
                .and_then(|a| a.first())
                .and_then(|x| val_str(x, "iframe_url"))
        });

        Some(AnimeDetails {
            banner: card.imdb_id.as_ref().map(|im| {
                format!("https://images.metahub.space/background/medium/{im}/img")
            }),
            studios: card.countries.clone(),
            facts,
            characters,
            voice_team,
            franchises,
            episodes,
            average_duration: avg_dur,
            season: val_str(v, "premier"),
            slogan: val_str(v, "slogan"),
            budget: val_str(v, "budget"),
            box_office: val_str(v, "fees_world"),
            directors,
            trailer_url,
            card,
        })
    }

    pub fn translations_from_raw(&self, v: &Value) -> Vec<TranslationOption> {
        let Some(col_id) = val_i64(v, "id") else {
            return vec![];
        };
        let voices = map_values_list(v, "voiceActing");
        let subs = map_values_list(v, "subtitle");
        let quality = val_str(v, "quality").unwrap_or_else(|| "1080p FHD".into());
        let eps_main = parse_episodes_from_value(v, None);
        if eps_main.is_empty() {
            return vec![];
        }

        let voice_hint = if !voices.is_empty() {
            let preview: Vec<String> = voices.iter().take(3).cloned().collect();
            if voices.len() > 3 {
                format!(" ({} +{} озв.)", preview.join(", "), voices.len() - 3)
            } else {
                format!(" ({})", preview.join(", "))
            }
        } else {
            String::new()
        };
        let sub_hint = if !subs.is_empty() { " · Субтитры" } else { "" };

        let main_embed = eps_main.first().and_then(|e| e.embed_url.clone());
        let mut out = vec![TranslationOption {
            id: format!("collaps:{col_id}"),
            provider: "collaps".into(),
            title: format!("Collaps FHD{voice_hint}{sub_hint}"),
            kind: "multi".into(),
            quality: quality.clone(),
            episodes_count: eps_main.len() as i32,
            embed_url: main_embed,
            episodes: eps_main,
        }];

        // Mirror CDN for instant failover if primary CDN has buffering
        let eps_mirror = parse_episodes_from_value(v, Some("api.namy.ws"));
        if !eps_mirror.is_empty() {
            let m_embed = eps_mirror.first().and_then(|e| e.embed_url.clone());
            out.push(TranslationOption {
                id: format!("collaps-mirror:{col_id}"),
                provider: "collaps".into(),
                title: format!("Collaps Зеркало (все озвучки){sub_hint}"),
                kind: "multi".into(),
                quality,
                episodes_count: eps_mirror.len() as i32,
                embed_url: m_embed,
                episodes: eps_mirror,
            });
        }

        out
    }

    pub fn genre_catalog() -> Vec<(i64, &'static str, &'static str)> {
        // (id, Russian label, Cinemeta English genre name)
        vec![
            (1, "Драма", "Drama"),
            (2, "Комедия", "Comedy"),
            (3, "Боевик", "Action"),
            (4, "Фантастика", "Sci-Fi"),
            (5, "Фэнтези", "Fantasy"),
            (6, "Триллер", "Thriller"),
            (7, "Криминал", "Crime"),
            (8, "Детектив", "Mystery"),
            (9, "Ужасы", "Horror"),
            (10, "Приключения", "Adventure"),
            (11, "Мелодрама", "Romance"),
            (12, "Семейный", "Family"),
            (13, "Документальный", "Documentary"),
            (14, "Биография", "Biography"),
            (15, "Военный", "War"),
            (16, "Исторический", "History"),
            (17, "Вестерн", "Western"),
            (18, "Мюзикл", "Music"),
            (19, "Спорт", "Sport"),
            (20, "Мультфильм", "Animation"),
        ]
    }
}

#[allow(dead_code)]
fn _unused(_: BTreeMap<String, String>, _: HashMap<String, String>) {}
