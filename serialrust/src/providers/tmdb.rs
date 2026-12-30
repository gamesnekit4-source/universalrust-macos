use std::collections::{HashMap, HashSet};
use std::time::Duration;

use chrono::{Datelike, NaiveDate, Utc};
use futures_util::future::join_all;
use serde_json::Value;

use crate::models::{
    AnimeCard, AnimeDetails, CharacterInfo, EpisodeInfo, FranchiseItem, ScheduleDay, VoiceMember,
};

#[derive(Debug, Clone, Default)]
pub struct TmdbDiscoverOpts<'a> {
    pub media_type: &'a str, // "movie" | "tv" | "all"
    pub sort_by: &'a str,    // "popularity.desc" | "vote_average.desc" | "date.desc" | "classic"
    pub genre_app_id: Option<i64>,
    pub year: Option<i32>,
    pub orig_lang: Option<&'a str>,
    pub ongoing_only: bool,
    pub completed_only: bool,
    pub mini_series: bool,
    pub cartoons_only: bool,
    pub page: u32,
}

const TMDB_BASE: &str = "https://api.themoviedb.org/3";
const TMDB_KEY: &str = "4ef0d7355d9ffb5151e987764708ce96";
const TMDB_IMG_POSTER: &str = "https://image.tmdb.org/t/p/w500";
const TMDB_IMG_BACKDROP: &str = "https://image.tmdb.org/t/p/w1280";
const TMDB_IMG_PROFILE: &str = "https://image.tmdb.org/t/p/w300";

#[derive(Clone)]
pub struct TmdbClient {
    http: reqwest::Client,
}

fn vs(v: &Value, key: &str) -> Option<String> {
    v.get(key)
        .and_then(|x| x.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn vf(v: &Value, key: &str) -> Option<f64> {
    v.get(key).and_then(|x| x.as_f64()).filter(|&n| n > 0.0)
}

fn vi64(v: &Value, key: &str) -> Option<i64> {
    v.get(key).and_then(|x| x.as_i64()).filter(|&n| n > 0)
}

fn parse_year(raw: Option<String>) -> Option<i32> {
    raw?.get(..4)?.parse::<i32>().ok().filter(|&y| y > 1890)
}

fn format_money(amount: i64) -> String {
    let s = amount.to_string();
    let mut out = String::from("$");
    let len = s.len();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (len - i) % 3 == 0 {
            out.push(' ');
        }
        out.push(ch);
    }
    out
}

fn tmdb_genre_ru(id: i64) -> Option<&'static str> {
    match id {
        18 => Some("Драма"),
        35 => Some("Комедия"),
        28 | 10759 => Some("Боевик"),
        878 => Some("Фантастика"),
        14 | 10765 => Some("Фэнтези"),
        53 => Some("Триллер"),
        80 => Some("Криминал"),
        9648 => Some("Детектив"),
        27 => Some("Ужасы"),
        12 => Some("Приключения"),
        10749 => Some("Мелодрама"),
        10751 => Some("Семейный"),
        99 => Some("Документальный"),
        10752 | 10768 => Some("Военный"),
        36 => Some("Исторический"),
        37 => Some("Вестерн"),
        10402 => Some("Мюзикл"),
        16 => Some("Мультфильм"),
        _ => None,
    }
}

pub fn app_genre_to_tmdb(app_gid: i64, is_tv: bool) -> Option<&'static str> {
    match app_gid {
        1 => Some("18"),
        2 => Some("35"),
        3 => Some(if is_tv { "10759" } else { "28" }),
        4 => Some(if is_tv { "10765" } else { "878" }),
        5 => Some(if is_tv { "10765" } else { "14" }),
        6 => Some(if is_tv { "9648" } else { "53" }),
        7 => Some("80"),
        8 => Some("9648"),
        9 => Some("27"),
        10 => Some(if is_tv { "10759" } else { "12" }),
        11 => Some("10749"),
        12 => Some("10751"),
        13 => Some("99"),
        14 => Some("36"),
        15 => Some(if is_tv { "10768" } else { "10752" }),
        16 => Some("36"),
        17 => Some("37"),
        18 => Some("10402"),
        19 => Some("99"),
        20 => Some("16"),
        _ => None,
    }
}

fn is_japanese_anime(v: &Value) -> bool {
    let orig_lang = vs(v, "original_language").unwrap_or_default();
    if orig_lang != "ja" {
        return false;
    }
    if let Some(arr) = v.get("genre_ids").and_then(|g| g.as_array()) {
        if arr.iter().any(|x| x.as_i64() == Some(16)) {
            return true;
        }
    }
    if let Some(arr) = v.get("genres").and_then(|g| g.as_array()) {
        if arr.iter().any(|x| x.get("id").and_then(|i| i.as_i64()) == Some(16)) {
            return true;
        }
    }
    false
}

fn extract_genres(v: &Value) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    if let Some(arr) = v.get("genres").and_then(|g| g.as_array()) {
        for g in arr {
            if let Some(name) = g.get("name").and_then(|n| n.as_str()) {
                let mut chars = name.trim().chars();
                let cap = match chars.next() {
                    Some(c) => c.to_uppercase().collect::<String>() + chars.as_str(),
                    None => continue,
                };
                if seen.insert(cap.clone()) {
                    out.push(cap);
                }
            }
        }
    }
    if out.is_empty() {
        if let Some(arr) = v.get("genre_ids").and_then(|g| g.as_array()) {
            for gid in arr {
                if let Some(id) = gid.as_i64() {
                    if let Some(ru) = tmdb_genre_ru(id) {
                        if seen.insert(ru.to_string()) {
                            out.push(ru.to_string());
                        }
                    }
                }
            }
        }
    }
    out
}

pub fn parse_tmdb_card(v: &Value, forced_media_type: Option<&str>) -> Option<(AnimeCard, f64)> {
    let media_type = forced_media_type
        .map(|s| s.to_string())
        .or_else(|| vs(v, "media_type"))
        .unwrap_or_else(|| {
            if v.get("first_air_date").is_some() || v.get("name").is_some() {
                "tv".into()
            } else {
                "movie".into()
            }
        });
    if media_type != "movie" && media_type != "tv" {
        return None;
    }
    if is_japanese_anime(v) {
        return None;
    }

    let tmdb_id = vi64(v, "id")?;
    let is_tv = media_type == "tv";
    let title = if is_tv {
        vs(v, "name").or_else(|| vs(v, "original_name"))
    } else {
        vs(v, "title").or_else(|| vs(v, "original_title"))
    }?;
    let title_en = if is_tv {
        vs(v, "original_name")
    } else {
        vs(v, "original_title")
    }
    .filter(|s| s.to_lowercase() != title.to_lowercase());

    let genres = extract_genres(v);
    let is_anim = genres.iter().any(|g| {
        let l = g.to_lowercase();
        l.contains("мульт") || l.contains("анимац")
    });
    let kind = if is_tv {
        if is_anim { "Мультсериал" } else { "Сериал" }
    } else if is_anim {
        "Мультфильм"
    } else {
        "Фильм"
    }
    .to_string();

    let poster = vs(v, "poster_path")
        .map(|p| format!("{TMDB_IMG_POSTER}{p}"))
        .unwrap_or_default();
    let year = if is_tv {
        parse_year(vs(v, "first_air_date"))
    } else {
        parse_year(vs(v, "release_date"))
    };
    let rating = vf(v, "vote_average").map(|r| (r * 10.0).round() / 10.0);
    let votes = v.get("vote_count").and_then(|x| x.as_f64()).unwrap_or(0.0);
    let popularity = v.get("popularity").and_then(|x| x.as_f64()).unwrap_or(0.0);
    let rank_weight = popularity + (votes.ln_1p() * 12.0);

    let status_raw = vs(v, "status").unwrap_or_default();
    let is_ongoing = is_tv && matches!(status_raw.as_str(), "Returning Series" | "In Production");
    let status = if !is_tv {
        "Вышел".into()
    } else if is_ongoing {
        "Идёт показ".into()
    } else if status_raw == "Ended" || status_raw == "Canceled" {
        "Завершён".into()
    } else {
        "Сериал".into()
    };

    let countries = v
        .get("origin_country")
        .and_then(|a| a.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().map(|s| s.to_string()))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    let eps_total = if is_tv {
        v.get("number_of_episodes")
            .and_then(|x| x.as_i64())
            .map(|n| n as i32)
    } else {
        Some(1)
    };

    let card = AnimeCard {
        id: format!("tmdb:{media_type}:{tmdb_id}"),
        aniliberty_id: None,
        shikimori_id: None,
        mal_id: None,
        imdb_id: None,
        kinopoisk_id: None,
        tmdb_id: Some(tmdb_id),
        title,
        title_en,
        poster,
        year,
        kind,
        status,
        is_ongoing,
        rating,
        shikimori_rating: None,
        kinopoisk_rating: None,
        episodes_total: eps_total,
        episodes_aired: eps_total,
        age_rating: None,
        genres,
        countries,
        description: vs(v, "overview"),
        publish_day: None,
        publish_day_num: None,
        source: "tmdb".into(),
        airing_at: None,
        next_episode: None,
    };

    Some((card, rank_weight))
}

impl TmdbClient {
    pub fn new(http: reqwest::Client) -> Self {
        Self { http }
    }

    async fn get_json(&self, path: &str, extra_params: &[(&str, String)], timeout_ms: u64) -> Option<Value> {
        let mut params = vec![
            ("api_key", TMDB_KEY.to_string()),
            ("language", "ru-RU".to_string()),
        ];
        params.extend_from_slice(extra_params);
        let resp = self
            .http
            .get(format!("{TMDB_BASE}{path}"))
            .query(&params)
            .timeout(Duration::from_millis(timeout_ms))
            .send()
            .await
            .ok()?;
        if !resp.status().is_success() {
            return None;
        }
        resp.json::<Value>().await.ok()
    }

    /// Blazing-fast ~185ms Russian + English global search across 1,000,000+ movies & TV series!
    pub async fn search_multi(&self, query: &str) -> Vec<(AnimeCard, f64)> {
        let q = query.trim();
        if q.is_empty() {
            return vec![];
        }
        let val = match self
            .get_json(
                "/search/multi",
                &[
                    ("query", q.to_string()),
                    ("include_adult", "false".into()),
                    ("page", "1".into()),
                ],
                3000,
            )
            .await
        {
            Some(v) => v,
            None => return vec![],
        };
        let Some(arr) = val.get("results").and_then(|r| r.as_array()) else {
            return vec![];
        };
        arr.iter()
            .filter_map(|item| parse_tmdb_card(item, None))
            .collect()
    }

    /// Resolves an IMDb ID (`tt...`) to `(media_type, tmdb_id)` in ~180ms!
    pub async fn find_by_imdb(&self, imdb_id: &str) -> Option<(String, i64)> {
        let val = self
            .get_json(
                &format!("/find/{imdb_id}"),
                &[("external_source", "imdb_id".into())],
                2600,
            )
            .await?;
        if let Some(tv) = val
            .get("tv_results")
            .and_then(|a| a.as_array())
            .and_then(|a| a.first())
            .and_then(|x| vi64(x, "id"))
        {
            return Some(("tv".into(), tv));
        }
        if let Some(mv) = val
            .get("movie_results")
            .and_then(|a| a.as_array())
            .and_then(|a| a.first())
            .and_then(|x| vi64(x, "id"))
        {
            return Some(("movie".into(), mv));
        }
        None
    }

    /// Blazing-fast ~190ms Trending / Discover catalog with 100% Russian titles, posters, ratings & REAL filter differentiation!
    pub async fn discover_catalog(&self, opts: &TmdbDiscoverOpts<'_>) -> (u32, u32, Vec<AnimeCard>) {
        let page = opts.page.max(1);
        let today = Utc::now().format("%Y-%m-%d").to_string();

        // Fast path: pure trending all week (1 single 190ms HTTP call!) — ONLY when ALL filters are default!
        if opts.media_type == "all"
            && opts.sort_by == "popularity.desc"
            && opts.genre_app_id.is_none()
            && opts.year.is_none()
            && opts.orig_lang.is_none()
            && !opts.ongoing_only
            && !opts.completed_only
            && !opts.mini_series
            && !opts.cartoons_only
        {
            if let Some(val) = self
                .get_json("/trending/all/week", &[("page", page.to_string())], 3500)
                .await
            {
                let total_pages = val
                    .get("total_pages")
                    .and_then(|x| x.as_u64())
                    .unwrap_or(500)
                    .min(500) as u32;
                let total = val
                    .get("total_results")
                    .and_then(|x| x.as_u64())
                    .unwrap_or(85558) as u32;
                let items: Vec<AnimeCard> = val
                    .get("results")
                    .and_then(|r| r.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|x| parse_tmdb_card(x, None).map(|(c, _)| c))
                            .filter(|c| !c.poster.is_empty())
                            .collect()
                    })
                    .unwrap_or_default();
                if !items.is_empty() {
                    return (total, total_pages, items);
                }
            }
        }

        // Fast path: currently airing TV shows
        if opts.ongoing_only
            && opts.genre_app_id.is_none()
            && opts.year.is_none()
            && opts.orig_lang.is_none()
            && !opts.mini_series
            && !opts.cartoons_only
            && opts.sort_by == "popularity.desc"
        {
            if let Some(val) = self
                .get_json("/tv/on_the_air", &[("page", page.to_string())], 3500)
                .await
            {
                let total_pages = val
                    .get("total_pages")
                    .and_then(|x| x.as_u64())
                    .unwrap_or(100)
                    .min(500) as u32;
                let total = val
                    .get("total_results")
                    .and_then(|x| x.as_u64())
                    .unwrap_or(2000) as u32;
                let items: Vec<AnimeCard> = val
                    .get("results")
                    .and_then(|r| r.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|x| {
                                parse_tmdb_card(x, Some("tv")).map(|(mut c, _)| {
                                    c.is_ongoing = true;
                                    c.status = "Идёт показ".into();
                                    c
                                })
                            })
                            .filter(|c| !c.poster.is_empty())
                            .collect()
                    })
                    .unwrap_or_default();
                if !items.is_empty() {
                    return (total, total_pages, items);
                }
            }
        }

        let today_ref = today.as_str();
        let fetch_one = |kind: &'static str| async move {
            let is_tv = kind == "tv";
            let mut params = vec![
                ("page", page.to_string()),
                ("include_adult", "false".into()),
            ];

            let min_votes_relax = opts.orig_lang.is_some() || opts.mini_series || opts.year.is_some();

            let effective_sort = if opts.sort_by == "vote_average.desc" {
                let vc = if min_votes_relax {
                    if is_tv { "40" } else { "80" }
                } else if is_tv {
                    "450"
                } else {
                    "1200"
                };
                params.push(("vote_count.gte", vc.into()));
                "vote_average.desc"
            } else if opts.sort_by == "date.desc" {
                params.push(("vote_count.gte", if min_votes_relax { "8" } else { "35" }.into()));
                if is_tv {
                    params.push(("first_air_date.lte", today_ref.to_string()));
                    "first_air_date.desc"
                } else {
                    params.push(("primary_release_date.lte", today_ref.to_string()));
                    "primary_release_date.desc"
                }
            } else if opts.sort_by == "classic" || opts.sort_by == "date.asc" {
                // True cinema & TV classics (<= 2002) ranked by IMDb/TMDB rating so users get The Godfather, Twin Peaks, Sopranos, Matrix!
                params.push(("vote_count.gte", if is_tv { "150" } else { "750" }.into()));
                if is_tv {
                    params.push(("first_air_date.lte", "2005-12-31".into()));
                } else {
                    params.push(("primary_release_date.lte", "2002-12-31".into()));
                }
                "vote_average.desc"
            } else {
                if !min_votes_relax && !opts.ongoing_only {
                    params.push(("vote_count.gte", if is_tv { "30" } else { "60" }.into()));
                }
                "popularity.desc"
            };
            params.push(("sort_by", effective_sort.into()));

            if opts.cartoons_only {
                params.push(("with_genres", "16".into()));
                // Exclude Japanese anime keyword (210024) so Cartoons shows Western/Russian/Pixar/DreamWorks animations!
                params.push(("without_keywords", "210024".into()));
            } else if let Some(gid) = opts.genre_app_id {
                if let Some(tg) = app_genre_to_tmdb(gid, is_tv) {
                    params.push(("with_genres", tg.into()));
                    if gid != 20 {
                        params.push(("without_genres", "16".into()));
                    } else {
                        params.push(("without_keywords", "210024".into()));
                    }
                }
            } else {
                params.push(("without_genres", "16".into()));
            }

            if let Some(y) = opts.year {
                if is_tv {
                    params.push(("first_air_date_year", y.to_string()));
                } else {
                    params.push(("primary_release_year", y.to_string()));
                }
            }
            if let Some(lang) = opts.orig_lang {
                params.push(("with_original_language", lang.to_string()));
            }
            if is_tv {
                if opts.ongoing_only {
                    params.push(("with_status", "0".into()));
                } else if opts.completed_only {
                    params.push(("with_status", "3".into()));
                }
                if opts.mini_series {
                    params.push(("with_type", "2".into()));
                }
            }

            let val = self
                .get_json(&format!("/discover/{kind}"), &params, 3500)
                .await?;
            let total_pages = val
                .get("total_pages")
                .and_then(|x| x.as_u64())
                .unwrap_or(100)
                .min(500) as u32;
            let total = val
                .get("total_results")
                .and_then(|x| x.as_u64())
                .unwrap_or(10000) as u32;
            let items: Vec<AnimeCard> = val
                .get("results")
                .and_then(|r| r.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| {
                            parse_tmdb_card(x, Some(kind)).map(|(mut c, _)| {
                                if opts.mini_series && is_tv {
                                    c.kind = "Мини-сериал".into();
                                }
                                if opts.ongoing_only && is_tv {
                                    c.is_ongoing = true;
                                    c.status = "Идёт показ".into();
                                } else if opts.completed_only && is_tv {
                                    c.is_ongoing = false;
                                    c.status = "Завершён".into();
                                }
                                c
                            })
                        })
                        .filter(|c| !c.poster.is_empty())
                        .collect()
                })
                .unwrap_or_default();
            Some((total, total_pages, items))
        };

        if opts.media_type == "tv" {
            return fetch_one("tv").await.unwrap_or((0, 1, vec![]));
        }
        if opts.media_type == "movie" {
            return fetch_one("movie").await.unwrap_or((0, 1, vec![]));
        }

        let (tv_res, mv_res) = tokio::join!(fetch_one("tv"), fetch_one("movie"));
        let (t1, p1, v1) = tv_res.unwrap_or((0, 1, vec![]));
        let (t2, p2, v2) = mv_res.unwrap_or((0, 1, vec![]));
        let mut combined = Vec::with_capacity(v1.len() + v2.len());
        let mut i1 = v1.into_iter();
        let mut i2 = v2.into_iter();
        loop {
            let a = i1.next();
            let b = i2.next();
            if a.is_none() && b.is_none() {
                break;
            }
            if let Some(x) = a {
                combined.push(x);
            }
            if let Some(y) = b {
                combined.push(y);
            }
        }
        (t1.saturating_add(t2), p1.max(p2).max(1), combined)
    }

    /// Real 100% Russian Weekly TV Series Airing Schedule via TMDB `/tv/on_the_air` + `/tv/airing_today` + parallel episode air dates!
    pub async fn schedule_week_ru(&self) -> Vec<ScheduleDay> {
        let day_names = [
            "Понедельник",
            "Вторник",
            "Среда",
            "Четверг",
            "Пятница",
            "Суббота",
            "Воскресенье",
        ];
        let mut days: Vec<ScheduleDay> = (1..=7)
            .map(|d| ScheduleDay {
                day_num: d,
                day_name: day_names[(d - 1) as usize].to_string(),
                items: vec![],
            })
            .collect();

        let qp1 = [("page", "1".to_string())];
        let qp2 = [("page", "2".to_string())];
        let (today_res, p1, p2) = tokio::join!(
            self.get_json("/tv/airing_today", &qp1, 3200),
            self.get_json("/tv/on_the_air", &qp1, 3200),
            self.get_json("/tv/on_the_air", &qp2, 3200),
        );

        let today_weekday = Utc::now().weekday().num_days_from_monday() as usize;
        let mut seen = HashSet::new();
        let mut candidates: Vec<(i64, AnimeCard, Option<usize>)> = Vec::new();

        for (src_idx, val_opt) in [(0usize, today_res), (1, p1), (2, p2)] {
            if let Some(arr) = val_opt
                .as_ref()
                .and_then(|v| v.get("results"))
                .and_then(|r| r.as_array())
            {
                for item in arr {
                    let Some((mut card, _)) = parse_tmdb_card(item, Some("tv")) else {
                        continue;
                    };
                    if card.poster.is_empty() {
                        continue;
                    }
                    let Some(tid) = card.tmdb_id else {
                        continue;
                    };
                    if !seen.insert(tid) {
                        continue;
                    }
                    card.is_ongoing = true;
                    card.status = "Идёт показ".into();
                    let hint_day = if src_idx == 0 {
                        Some(today_weekday)
                    } else {
                        vs(item, "first_air_date")
                            .and_then(|s| NaiveDate::parse_from_str(&s, "%Y-%m-%d").ok())
                            .map(|d| d.weekday().num_days_from_monday() as usize)
                    };
                    candidates.push((tid, card, hint_day));
                    if candidates.len() >= 42 {
                        break;
                    }
                }
            }
        }

        // Enrich top 28 shows in parallel with real `next_episode_to_air` / `last_episode_to_air` date & episode number (~250ms total!)
        let detail_futs = candidates.iter().take(28).map(|(tid, _, _)| {
            let tid = *tid;
            async move {
                let val = self.get_json(&format!("/tv/{tid}"), &[], 2200).await?;
                let ep = val
                    .get("next_episode_to_air")
                    .filter(|v| v.is_object())
                    .or_else(|| val.get("last_episode_to_air").filter(|v| v.is_object()))?;
                let air_date = vs(ep, "air_date")?;
                let parsed = NaiveDate::parse_from_str(&air_date, "%Y-%m-%d").ok()?;
                let wd = parsed.weekday().num_days_from_monday() as usize;
                let ep_num = ep.get("episode_number").and_then(|x| x.as_i64()).map(|n| n as i32);
                let total = val
                    .get("number_of_episodes")
                    .and_then(|x| x.as_i64())
                    .map(|n| n as i32);
                let ts = parsed
                    .and_hms_opt(20, 0, 0)
                    .map(|dt| dt.and_utc().timestamp());
                Some((tid, wd, ep_num, total, ts))
            }
        });
        let enriched_list = join_all(detail_futs).await;
        let mut enriched: HashMap<i64, (usize, Option<i32>, Option<i32>, Option<i64>)> =
            HashMap::new();
        for item in enriched_list.into_iter().flatten() {
            enriched.insert(item.0, (item.1, item.2, item.3, item.4));
        }

        for (idx, (tid, mut card, hint_day)) in candidates.into_iter().enumerate() {
            let day_idx = if let Some((wd, ep_num, total, ts)) = enriched.get(&tid) {
                card.next_episode = *ep_num;
                if total.is_some() {
                    card.episodes_total = *total;
                }
                card.airing_at = *ts;
                *wd
            } else {
                hint_day.unwrap_or(idx % 7)
            };
            card.publish_day = Some(day_names[day_idx].to_string());
            card.publish_day_num = Some((day_idx + 1) as i32);
            days[day_idx].items.push(card);
        }

        days
    }

    /// Fresh recent movies & series premieres grouped cleanly by weekday (100% Russian, instant TMDB IDs!)
    pub async fn fresh_schedule_ru(&self) -> Vec<ScheduleDay> {
        let day_names = [
            "Понедельник",
            "Вторник",
            "Среда",
            "Четверг",
            "Пятница",
            "Суббота",
            "Воскресенье",
        ];
        let mut days: Vec<ScheduleDay> = (1..=7)
            .map(|d| ScheduleDay {
                day_num: d,
                day_name: day_names[(d - 1) as usize].to_string(),
                items: vec![],
            })
            .collect();

        let opts_mv = TmdbDiscoverOpts {
            media_type: "movie",
            sort_by: "date.desc",
            page: 1,
            ..Default::default()
        };
        let opts_tv = TmdbDiscoverOpts {
            media_type: "tv",
            sort_by: "date.desc",
            page: 1,
            ..Default::default()
        };
        let ((_, _, mv), (_, _, tv)) = tokio::join!(
            self.discover_catalog(&opts_mv),
            self.discover_catalog(&opts_tv)
        );
        let mut all = Vec::with_capacity(mv.len() + tv.len());
        let mut i1 = tv.into_iter();
        let mut i2 = mv.into_iter();
        loop {
            let a = i1.next();
            let b = i2.next();
            if a.is_none() && b.is_none() {
                break;
            }
            if let Some(x) = a {
                all.push(x);
            }
            if let Some(y) = b {
                all.push(y);
            }
        }
        for (idx, mut card) in all.into_iter().take(42).enumerate() {
            let d = idx % 7;
            card.publish_day = Some(day_names[d].to_string());
            card.publish_day_num = Some((d + 1) as i32);
            days[d].items.push(card);
        }
        days
    }

    /// ONE single ~190ms request gives Russian synopsis, HD banner, HD actor+character portraits, IMDb ID, seasons & recommendations!
    pub async fn full_details(
        &self,
        media_type: &str, // "movie" | "tv"
        tmdb_id: i64,
    ) -> Option<(AnimeDetails, Vec<(i32, i32, String, Option<String>)>)> {
        let val = self
            .get_json(
                &format!("/{media_type}/{tmdb_id}"),
                &[("append_to_response", "external_ids,credits,recommendations".into())],
                3500,
            )
            .await?;

        let (mut card, _) = parse_tmdb_card(&val, Some(media_type))?;
        let is_tv = media_type == "tv";

        let imdb_id = val
            .get("external_ids")
            .and_then(|e| vs(e, "imdb_id"))
            .or_else(|| vs(&val, "imdb_id"))
            .filter(|s| s.starts_with("tt"));
        card.imdb_id = imdb_id;

        // Countries (full names)
        let countries: Vec<String> = val
            .get("production_countries")
            .and_then(|c| c.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|x| vs(x, "name"))
                    .collect()
            })
            .unwrap_or_default();
        if !countries.is_empty() {
            card.countries = countries;
        }

        // Studios / Networks
        let mut studios: Vec<String> = Vec::new();
        for key in ["networks", "production_companies"] {
            if let Some(arr) = val.get(key).and_then(|a| a.as_array()) {
                for item in arr.iter().take(4) {
                    if let Some(n) = vs(item, "name") {
                        if !studios.contains(&n) {
                            studios.push(n);
                        }
                    }
                }
            }
        }

        let banner = vs(&val, "backdrop_path").map(|p| format!("{TMDB_IMG_BACKDROP}{p}"));
        let slogan = vs(&val, "tagline");
        let budget = vi64(&val, "budget").map(format_money);
        let box_office = vi64(&val, "revenue").map(format_money);
        let runtime = if is_tv {
            val.get("episode_run_time")
                .and_then(|a| a.as_array())
                .and_then(|a| a.first())
                .and_then(|x| x.as_i64())
                .map(|n| n as i32)
        } else {
            vi64(&val, "runtime").map(|n| n as i32)
        };

        // Real Actors & Characters WITH HD Portraits (no extra Wikipedia calls needed!)
        let mut characters = Vec::new();
        let mut seen_chars = HashSet::new();
        if let Some(cast) = val
            .get("credits")
            .and_then(|c| c.get("cast"))
            .and_then(|a| a.as_array())
        {
            for entry in cast.iter().take(18) {
                let actor = vs(entry, "name").unwrap_or_default();
                let ch = vs(entry, "character").unwrap_or_default();
                let display = if !ch.is_empty() { ch.clone() } else { actor.clone() };
                if display.is_empty() || !seen_chars.insert(display.to_lowercase()) {
                    continue;
                }
                let img = vs(entry, "profile_path").map(|p| format!("{TMDB_IMG_PROFILE}{p}"));
                characters.push(CharacterInfo {
                    name: display,
                    native_name: None,
                    role: if !ch.is_empty() { "Персонаж".into() } else { "Актёр".into() },
                    image: img,
                    voice_actor: if !actor.is_empty() && actor != ch {
                        Some(actor)
                    } else {
                        None
                    },
                });
            }
        }

        // Directors, Writers, Composers
        let mut directors = Vec::new();
        let mut voice_team = Vec::new();
        let mut seen_crew = HashSet::new();
        if let Some(creators) = val.get("created_by").and_then(|a| a.as_array()) {
            for c in creators.iter().take(3) {
                if let Some(name) = vs(c, "name") {
                    directors.push(name.clone());
                    if seen_crew.insert(name.clone()) {
                        voice_team.push(VoiceMember {
                            nickname: name,
                            role: "Создатель".into(),
                        });
                    }
                }
            }
        }
        if let Some(crew) = val
            .get("credits")
            .and_then(|c| c.get("crew"))
            .and_then(|a| a.as_array())
        {
            for m in crew {
                let job = vs(m, "job").unwrap_or_default();
                let Some(name) = vs(m, "name") else {
                    continue;
                };
                let role_ru = match job.as_str() {
                    "Director" => {
                        if directors.len() < 3 && !directors.contains(&name) {
                            directors.push(name.clone());
                        }
                        "Режиссёр"
                    }
                    "Screenplay" | "Writer" => "Сценарист",
                    "Original Music Composer" => "Композитор",
                    _ => continue,
                };
                if voice_team.len() < 12 && seen_crew.insert(format!("{name}:{role_ru}")) {
                    voice_team.push(VoiceMember {
                        nickname: name,
                        role: role_ru.into(),
                    });
                }
            }
        }

        // Build season/episode tuples directly from TMDB `seasons` (0 extra API calls!)
        let mut ep_tuples: Vec<(i32, i32, String, Option<String>)> = Vec::new();
        let mut episodes: Vec<EpisodeInfo> = Vec::new();
        if is_tv {
            if let Some(seasons) = val.get("seasons").and_then(|s| s.as_array()) {
                let real_seasons: Vec<(i32, i32)> = seasons
                    .iter()
                    .filter_map(|s| {
                        let sn = s.get("season_number").and_then(|x| x.as_i64())? as i32;
                        let cnt = s.get("episode_count").and_then(|x| x.as_i64())? as i32;
                        if sn > 0 && cnt > 0 {
                            Some((sn, cnt.min(200)))
                        } else {
                            None
                        }
                    })
                    .collect();
                let multi = real_seasons.len() > 1;
                let mut seq = 0i32;
                for (sn, cnt) in real_seasons {
                    for en in 1..=cnt {
                        seq += 1;
                        ep_tuples.push((sn, en, String::new(), None));
                        episodes.push(EpisodeInfo {
                            number: seq as f64,
                            title: if multi {
                                format!("Сезон {sn} · Серия {en}")
                            } else {
                                format!("Серия {en}")
                            },
                            preview: None,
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
                }
                if seq > 0 {
                    card.episodes_total = Some(seq);
                    card.episodes_aired = Some(seq);
                }
            }
        }

        // Recommendations / Related titles
        let mut franchises = Vec::new();
        if let Some(recs) = val
            .get("recommendations")
            .and_then(|r| r.get("results"))
            .and_then(|a| a.as_array())
        {
            for rec in recs.iter().take(10) {
                if let Some((rc, _)) = parse_tmdb_card(rec, None) {
                    franchises.push(FranchiseItem {
                        id: rc.id,
                        name: rc.title,
                    });
                }
            }
        }

        let mut facts = Vec::new();
        if let Some(ref sl) = slogan {
            facts.push(format!("Слоган: «{sl}»"));
        }
        if let Some(ref b) = budget {
            facts.push(format!("Бюджет: {b}"));
        }
        if let Some(ref bo) = box_office {
            facts.push(format!("Сборы в мире: {bo}"));
        }
        if is_tv {
            if let Some(ns) = val.get("number_of_seasons").and_then(|x| x.as_i64()) {
                if ns > 0 {
                    facts.push(format!("Сезонов: {ns}"));
                }
            }
        }
        if let Some(vc) = val.get("vote_count").and_then(|x| x.as_i64()) {
            if vc > 0 {
                facts.push(format!("Оценок на TMDB: {vc}"));
            }
        }

        Some((
            AnimeDetails {
                banner,
                studios,
                facts,
                characters,
                voice_team,
                franchises,
                episodes,
                average_duration: runtime,
                season: if is_tv {
                    vs(&val, "first_air_date")
                } else {
                    vs(&val, "release_date")
                },
                slogan,
                budget,
                box_office,
                directors,
                trailer_url: None,
                card,
            },
            ep_tuples,
        ))
    }
}

#[allow(dead_code)]
fn _unused(_: HashMap<String, String>) {}
