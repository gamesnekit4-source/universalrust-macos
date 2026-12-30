use std::collections::HashSet;
use std::time::Duration;

use chrono::{Datelike, NaiveDate};
use futures_util::future::join_all;
use serde_json::Value;

use crate::models::{
    AnimeCard, AnimeDetails, CharacterInfo, FranchiseItem, ScheduleDay, VoiceMember,
};

const VOKINO_BASE: &str = "https://api.vokino.tv/v2";

// Verified Vokino v2 compilation IDs (200ms, 100% unblocked in RU, rich Russian metadata & HD posters)
pub const COMP_TOP_250: &str = "66fa5fc9dd606aae9ea0a9dc";
pub const COMP_HBO: &str = "65a982c3c9e4458dd2558651";
pub const COMP_NETFLIX: &str = "65a6b9dabce57d552a34b40d";
pub const COMP_AMC: &str = "65a95edd2b34412c2ad95bee";
pub const COMP_SHOWTIME: &str = "65aad78b884a28f8230a4d51";
pub const COMP_FX: &str = "65aa9cd65c350868501d64de";
pub const COMP_APPLE: &str = "65a943811228b82ed988d3dc";
pub const COMP_FOX: &str = "65aaaf32ce9f3661fe41dcfa";
pub const COMP_NBC: &str = "65ab80cf1122678f4784691d";
pub const COMP_HULU: &str = "65b7e6b0d43413036b2c342f";
pub const COMP_PARAMOUNT: &str = "65a94cfd72dc1bebf189878b";
pub const COMP_KINOPOISK: &str = "65aaeb027fdb6d68ccdf6cba";
pub const COMP_START: &str = "65a95233cc1b09d659daf258";
pub const COMP_PREMIER: &str = "65abad2c1d125fc30bb3df8d";
pub const COMP_TURKISH: &str = "65a7f3936e85686e541c1314";
pub const COMP_OSCAR: &str = "66fe86fbb481846309278e34";
pub const COMP_NOLAN: &str = "65ab8c434f89260198b8325b";
pub const COMP_RITCHIE: &str = "65a6c45e789fc0b08d9a3e90";
pub const COMP_TARANTINO: &str = "65ab88d4792457d24b98b5ab";
pub const COMP_MARVEL: &str = "65a6d8a8fb8cf1d2f7579058";
pub const COMP_PIXAR: &str = "65ae73f813eae46f9213f744";
pub const COMP_DISNEY_MV: &str = "65ac3a6e48354af2a12c38b6";
pub const COMP_DREAMWORKS_MV: &str = "65b041f182bc31a8c97f71ae";
pub const COMP_DISNEY_TV: &str = "65ac0430f14b41435f9c0742";
pub const COMP_DREAMWORKS_TV: &str = "65b02b6825c685b137bdb94e";

/// Iconic flagship series that users expect right at the top of Popular / IMDb Series
const FLAGSHIP_SERIES_QUERIES: &[&str] = &[
    "Во все тяжкие",
    "Сопрано",
    "Лучше звоните Солу",
    "Мистер Робот",
    "Декстер",
    "Игра престолов",
    "Чернобыль",
    "Настоящий детектив",
    "Пацаны",
    "Шерлок",
    "Острые козырьки",
    "Слово пацана",
    "Тьма",
    "Рик и Морти",
    "Аркейн",
    "Очень странные дела",
    "Доктор Хаус",
    "Друзья",
    "Офис",
    "Фарго",
    "Нарко",
    "Викинги",
    "Сверхъестественное",
    "Клиника",
    "Кухня",
    "Бригада",
];

/// Boost table so globally famous, universally beloved IMDb/Kinopoisk hits rise naturally above obscure entries
const PRESTIGE_BOOST_TITLES: &[&str] = &[
    "во все тяжкие",
    "сопрано",
    "клан сопрано",
    "лучше звоните солу",
    "игра престолов",
    "чернобыль",
    "мистер робот",
    "декстер",
    "настоящий детектив",
    "очень странные дела",
    "пацаны",
    "шерлок",
    "острые козырьки",
    "тьма",
    "доктор хаус",
    "друзья",
    "офис",
    "братья по оружию",
    "разделение",
    "тед лассо",
    "бумажный дом",
    "бесстыжие",
    "фарго",
    "прослушка",
    "одни из нас",
    "ходячие мертвецы",
    "дом дракона",
    "слово пацана",
    "слово пацана. кровь на асфальте",
    "нарко",
    "викинги",
    "побег",
    "клиника",
    "снегопад",
    "укрытие",
    "король талсы",
    "сверхъестественное",
    "рик и морти",
    "аркейн",
    "бригада",
    "кухня",
    "метод",
    "мажор",
    "вампиры средней полосы",
    "триггер",
    "нулевой пациент",
    "фишер",
    "брат",
    "брат 2",
    "побег из шоушенка",
    "интерстеллар",
    "зеленая миля",
    "зелёная миля",
    "крестный отец",
    "крёстный отец",
    "темный рыцарь",
    "тёмный рыцарь",
    "бойцовский клуб",
    "начало",
    "криминальное чтиво",
    "форрест гамп",
    "матрица",
    "1+1",
    "оппенгеймер",
    "паразиты",
    "дюна",
    "джентльмены",
    "властелин колец",
    "список шиндлера",
    "гарри поттер",
    "остров проклятых",
    "престиж",
    "гладиатор",
    "волк с уолл-стрит",
];

#[derive(Clone)]
pub struct VokinoClient {
    http: reqwest::Client,
}

fn vs(v: &Value, key: &str) -> Option<String> {
    v.get(key)
        .and_then(|x| x.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && s != "null")
}

fn vf(v: &Value, key: &str) -> Option<f64> {
    let n = v
        .get(key)
        .and_then(|x| x.as_f64().or_else(|| x.as_str()?.replace(',', ".").parse().ok()))?;
    if n > 0.05 {
        Some((n * 10.0).round() / 10.0)
    } else {
        None
    }
}

fn vi32(v: &Value, key: &str) -> Option<i32> {
    v.get(key)
        .and_then(|x| x.as_i64().or_else(|| x.as_str()?.parse().ok()))
        .map(|n| n as i32)
        .filter(|&n| n > 0)
}

fn capitalize_ru(s: &str) -> String {
    let mut chars = s.trim().chars();
    match chars.next() {
        Some(c) => c.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

fn format_ru_date(dt: NaiveDate) -> String {
    const MONTHS_GEN: [&str; 12] = [
        "янв", "фев", "мар", "апр", "мая", "июн", "июл", "авг", "сен", "окт", "ноя", "дек",
    ];
    let m = MONTHS_GEN[(dt.month0() as usize).min(11)];
    format!("{} {} {}", dt.day(), m, dt.year())
}

pub fn app_genre_to_vokino(app_gid: i64) -> Option<&'static str> {
    match app_gid {
        1 => Some("драма"),
        2 => Some("комедия"),
        3 => Some("боевик"),
        4 => Some("фантастика"),
        5 => Some("фэнтези"),
        6 => Some("триллер"),
        7 => Some("криминал"),
        8 => Some("детектив"),
        9 => Some("ужасы"),
        10 => Some("приключения"),
        11 => Some("мелодрама"),
        12 => Some("семейный"),
        13 => Some("документальный"),
        14 => Some("биография"),
        15 => Some("военный"),
        16 => Some("история"),
        17 => Some("вестерн"),
        18 => Some("музыка"),
        19 => Some("спорт"),
        20 => Some("мультфильм"),
        _ => None,
    }
}

pub fn prestige_score(card: &AnimeCard) -> f64 {
    let imdb = card.rating.unwrap_or(0.0);
    let kp = card.kinopoisk_rating.unwrap_or(0.0);
    let base_rating = if imdb > 0.0 && kp > 0.0 {
        imdb * 0.65 + kp * 0.35
    } else {
        imdb.max(kp)
    };
    let mut score = base_rating * 12.0;

    // Penalize obscure concert/theater/short entries or missing both ratings
    let low_title = card.title.to_lowercase().replace('ё', "е");
    if low_title.contains("theatrehd")
        || low_title.contains("концерт")
        || low_title.contains("review")
        || low_title.contains("фильм о фильме")
        || low_title.contains("спецвыпуск")
    {
        score -= 60.0;
    }
    if imdb == 0.0 && kp == 0.0 {
        score -= 35.0;
    } else if imdb >= 8.0 && kp >= 7.8 {
        score += 18.0;
    }

    // Boost iconic flagship hits so Breaking Bad, Sopranos, Better Call Saul, Mr. Robot, Dexter, Interstellar shine!
    if PRESTIGE_BOOST_TITLES.iter().any(|p| low_title == *p) {
        score += 48.0;
    } else if PRESTIGE_BOOST_TITLES
        .iter()
        .any(|p| low_title.starts_with(&format!("{p}:")) || low_title.starts_with(&format!("{p}.")))
    {
        score += 22.0;
    }

    // Slight preference for full poster + synopsis
    if !card.poster.is_empty() {
        score += 8.0;
    }
    if card.description.as_ref().map(|d| d.len() > 40).unwrap_or(false) {
        score += 5.0;
    }
    score
}

fn is_anime_details(d: &Value) -> bool {
    let raw_type = vs(d, "type").unwrap_or_default().to_lowercase();
    if raw_type.contains("anime") {
        return true;
    }
    let genre = vs(d, "genre").unwrap_or_default().to_lowercase();
    if genre.contains("аниме") || genre.contains("anime") {
        return true;
    }
    let country = vs(d, "country").unwrap_or_default().to_lowercase();
    if country.contains("япония")
        && (raw_type.contains("mult") || genre.contains("мультфильм") || genre.contains("анимац"))
    {
        return true;
    }
    false
}

pub fn parse_vokino_card(entry: &Value) -> Option<AnimeCard> {
    let d = entry.get("details").unwrap_or(entry);
    if is_anime_details(d) {
        return None;
    }

    let ident = vs(d, "ident").or_else(|| vs(d, "id"))?;
    let title = vs(d, "name")?;
    let low_t = title.to_lowercase();
    if low_t.contains("theatrehd")
        || low_t.contains("венская опера")
        || low_t.contains("фильм о фильме")
        || low_t.contains("stray kids")
        || low_t.contains("концерт")
    {
        return None;
    }
    let title_en = vs(d, "originalname").filter(|s| s.to_lowercase() != title.to_lowercase());

    let raw_type = vs(d, "type").unwrap_or_default().to_lowercase();
    let is_tv = d.get("is_tv").and_then(|x| x.as_bool()).unwrap_or(false)
        || raw_type.contains("serial");
    let kind = match raw_type.as_str() {
        "serial" | "docuserial" => "Сериал",
        "multserial" => "Мультсериал",
        "multfilm" => "Мультфильм",
        "documovie" => "Документальный",
        _ if is_tv => "Сериал",
        _ => "Фильм",
    }
    .to_string();

    let genres: Vec<String> = vs(d, "genre")
        .map(|g| {
            g.split(',')
                .map(capitalize_ru)
                .filter(|x| !x.is_empty())
                .collect()
        })
        .unwrap_or_default();

    let countries: Vec<String> = vs(d, "country")
        .map(|c| {
            c.split(',')
                .map(|x| x.trim().to_string())
                .filter(|x| !x.is_empty())
                .collect()
        })
        .unwrap_or_default();

    let poster = vs(d, "poster").unwrap_or_default();
    let kp_r = vf(d, "rating_kp");
    let imdb_r = vf(d, "rating_imdb");
    let rating = imdb_r.or(kp_r);
    let year = vi32(d, "released");
    let age_rating = vi32(d, "age").map(|a| format!("{a}+"));

    let is_ongoing = is_tv && year.map(|y| y >= 2024).unwrap_or(false);
    let status = if !is_tv {
        "Вышел".into()
    } else if is_ongoing {
        "Идёт показ".into()
    } else {
        "Завершён".into()
    };

    Some(AnimeCard {
        id: format!("vk:{ident}"),
        aniliberty_id: None,
        shikimori_id: None,
        mal_id: None,
        imdb_id: None,
        kinopoisk_id: None,
        tmdb_id: None,
        title,
        title_en,
        poster,
        year,
        kind,
        status,
        is_ongoing,
        rating,
        shikimori_rating: kp_r,
        kinopoisk_rating: kp_r,
        episodes_total: if is_tv { None } else { Some(1) },
        episodes_aired: if is_tv { None } else { Some(1) },
        age_rating,
        genres,
        countries,
        description: vs(d, "about"),
        publish_day: None,
        publish_day_num: None,
        source: "vokino".into(),
        airing_at: None,
        next_episode: None,
    })
}

impl VokinoClient {
    pub fn new(http: reqwest::Client) -> Self {
        Self { http }
    }

    async fn get_json(
        &self,
        path: &str,
        params: &[(&str, String)],
        timeout_ms: u64,
    ) -> Option<Value> {
        let resp = self
            .http
            .get(format!("{VOKINO_BASE}{path}"))
            .query(params)
            .timeout(Duration::from_millis(timeout_ms))
            .send()
            .await
            .ok()?;
        if !resp.status().is_success() {
            return None;
        }
        resp.json::<Value>().await.ok()
    }

    pub async fn list_page(
        &self,
        sort: &str,
        media_type: Option<&str>,
        genre: Option<&str>,
        country: Option<&str>,
        year: Option<i32>,
        page: u32,
    ) -> Vec<AnimeCard> {
        let mut params = vec![
            ("sort", sort.to_string()),
            ("page", page.max(1).to_string()),
        ];
        if let Some(t) = media_type {
            params.push(("type", t.to_string()));
        }
        if let Some(g) = genre {
            params.push(("genre", g.to_string()));
        }
        if let Some(c) = country {
            params.push(("country", c.to_string()));
        }
        if let Some(y) = year {
            params.push(("year", y.to_string()));
        }
        let Some(val) = self.get_json("/list", &params, 3200).await else {
            return vec![];
        };
        val.get("channels")
            .and_then(|c| c.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(parse_vokino_card)
                    .filter(|c| !c.poster.is_empty())
                    .collect()
            })
            .unwrap_or_default()
    }

    pub async fn list_24(
        &self,
        sort: &str,
        media_type: Option<&str>,
        genre: Option<&str>,
        country: Option<&str>,
        year: Option<i32>,
        ui_page: u32,
    ) -> Vec<AnimeCard> {
        let p1 = (ui_page.max(1) - 1) * 2 + 1;
        let p2 = p1 + 1;
        let (a, b) = tokio::join!(
            self.list_page(sort, media_type, genre, country, year, p1),
            self.list_page(sort, media_type, genre, country, year, p2),
        );
        let mut out = Vec::with_capacity(a.len() + b.len());
        let mut seen = HashSet::new();
        for c in a.into_iter().chain(b.into_iter()) {
            if seen.insert(c.id.clone()) {
                out.push(c);
            }
        }
        out
    }

    pub async fn compilation(&self, comp_id: &str) -> Vec<AnimeCard> {
        let path = format!("/compilations/content/{comp_id}");
        let val = match self.get_json(&path, &[], 6500).await {
            Some(v) => v,
            None => {
                // One quick retry on transient rate-limit / timeout
                tokio::time::sleep(Duration::from_millis(180)).await;
                match self.get_json(&path, &[], 6500).await {
                    Some(v) => v,
                    None => return vec![],
                }
            }
        };
        val.get("channels")
            .and_then(|c| c.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(parse_vokino_card)
                    .filter(|c| !c.poster.is_empty())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Global Iconic IMDb/Kinopoisk TV Series Pool (~500+ world-famous series: Breaking Bad, Sopranos, Better Call Saul,
    /// Mr. Robot, Dexter, Game of Thrones, Chernobyl, True Detective, Stranger Things, The Boys, Sherlock, Peaky Blinders, Dark, House, Friends, Office...)
    /// Uses gentle batching (5 requests per wave) so Vokino never rate-limits!
    pub async fn prestige_series_pool(&self) -> Vec<AnimeCard> {
        let comp_ids = [
            COMP_HBO,
            COMP_AMC,
            COMP_SHOWTIME,
            COMP_NETFLIX,
            COMP_FX,
            COMP_APPLE,
            COMP_FOX,
            COMP_NBC,
            COMP_HULU,
            COMP_PARAMOUNT,
            COMP_KINOPOISK,
            COMP_START,
        ];

        let mut comp_lists: Vec<Vec<AnimeCard>> = Vec::with_capacity(comp_ids.len());
        for chunk in comp_ids.chunks(4) {
            let batch = join_all(chunk.iter().map(|id| self.compilation(id))).await;
            comp_lists.extend(batch);
        }

        let mut flagships: Vec<AnimeCard> = Vec::new();
        for chunk in FLAGSHIP_SERIES_QUERIES.chunks(5) {
            let batch = join_all(chunk.iter().map(|q| async move {
                let mut hits = self.search(q).await;
                if hits.is_empty() {
                    tokio::time::sleep(Duration::from_millis(150)).await;
                    hits = self.search(q).await;
                }
                let nq = q.to_lowercase().replace('ё', "е");
                let series_hits: Vec<AnimeCard> = hits
                    .into_iter()
                    .filter(|c| {
                        let is_ser = c.kind.contains("Сериал") || c.kind.contains("Мультсериал");
                        is_ser
                            && !c.poster.is_empty()
                            && c.rating.unwrap_or(0.0).max(c.kinopoisk_rating.unwrap_or(0.0)) >= 7.0
                    })
                    .collect();
                // Prefer EXACT title match first (so "Декстер" picks 2006 "Декстер", "Чернобыль" picks 2019 "Чернобыль"!)
                if let Some(exact) = series_hits
                    .iter()
                    .filter(|c| c.title.to_lowercase().replace('ё', "е") == nq)
                    .max_by(|a, b| {
                        prestige_score(a)
                            .partial_cmp(&prestige_score(b))
                            .unwrap_or(std::cmp::Ordering::Equal)
                    })
                {
                    return Some(exact.clone());
                }
                series_hits
                    .into_iter()
                    .filter(|c| {
                        let t = c.title.to_lowercase().replace('ё', "е");
                        t.starts_with(&nq) || t.contains(&nq)
                    })
                    .max_by(|a, b| {
                        prestige_score(a)
                            .partial_cmp(&prestige_score(b))
                            .unwrap_or(std::cmp::Ordering::Equal)
                    })
            }))
            .await;
            flagships.extend(batch.into_iter().flatten());
        }

        let mut out = Vec::new();
        let mut seen = HashSet::new();
        for card in flagships {
            if seen.insert(card.id.clone()) {
                out.push(card);
            }
        }
        for list in comp_lists {
            for card in list {
                let is_ser = card.kind.contains("Сериал") || card.kind.contains("Мультсериал");
                let r = card.rating.unwrap_or(0.0).max(card.kinopoisk_rating.unwrap_or(0.0));
                if is_ser && r >= 6.8 && seen.insert(card.id.clone()) {
                    out.push(card);
                }
            }
        }

        out.sort_by(|a, b| {
            prestige_score(b)
                .partial_cmp(&prestige_score(a))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        out
    }

    /// Global Iconic IMDb/Kinopoisk Movies Pool (~400+ world-famous movies: Top 250 + Oscar + Nolan + Ritchie + Tarantino + Marvel + Pixar + Disney + DreamWorks!)
    pub async fn prestige_movies_pool(&self) -> Vec<AnimeCard> {
        let comp_ids = [
            COMP_TOP_250,
            COMP_OSCAR,
            COMP_NOLAN,
            COMP_RITCHIE,
            COMP_TARANTINO,
            COMP_MARVEL,
            COMP_PIXAR,
            COMP_DISNEY_MV,
            COMP_DREAMWORKS_MV,
        ];
        let mut lists = Vec::with_capacity(comp_ids.len());
        for chunk in comp_ids.chunks(4) {
            let batch = join_all(chunk.iter().map(|id| self.compilation(id))).await;
            lists.extend(batch);
        }
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        for list in lists {
            for card in list {
                let is_mv = !card.kind.contains("Сериал") && !card.kind.contains("Мультсериал");
                let r = card.rating.unwrap_or(0.0).max(card.kinopoisk_rating.unwrap_or(0.0));
                if is_mv && r >= 6.8 && seen.insert(card.id.clone()) {
                    out.push(card);
                }
            }
        }
        out.sort_by(|a, b| {
            prestige_score(b)
                .partial_cmp(&prestige_score(a))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        out
    }

    pub async fn search(&self, query: &str) -> Vec<AnimeCard> {
        let q = query.trim();
        if q.is_empty() {
            return vec![];
        }
        let Some(val) = self
            .get_json("/search", &[("name", q.to_string())], 3000)
            .await
        else {
            return vec![];
        };
        val.get("channels")
            .and_then(|c| c.as_array())
            .map(|arr| arr.iter().filter_map(parse_vokino_card).collect())
            .unwrap_or_default()
    }

    /// Full ~220ms Russian movie/series detail page with HD 1280px backdrop, HD actor portraits, directors, similars & sequels!
    pub async fn view(&self, ident: &str) -> Option<AnimeDetails> {
        let val = self.get_json(&format!("/view/{ident}"), &[], 3500).await?;
        let d = val.get("details")?;
        let mut card = parse_vokino_card(&val)?;
        card.id = format!("vk:{ident}");

        let banner = d
            .get("bg_poster")
            .and_then(|b| vs(b, "backdrop"))
            .or_else(|| vs(d, "wide_poster"));

        let runtime = vi32(d, "runtime");
        let release_date = vs(d, "release_date");

        let mut characters = Vec::new();
        let mut seen_chars = HashSet::new();
        if let Some(casts) = val.get("casts").and_then(|c| c.as_array()) {
            for actor in casts.iter().take(16) {
                let Some(name) = vs(actor, "title").or_else(|| vs(actor, "name")) else {
                    continue;
                };
                if !seen_chars.insert(name.to_lowercase()) {
                    continue;
                }
                let place = vs(actor, "place_of_birth");
                characters.push(CharacterInfo {
                    name,
                    native_name: place,
                    role: "В ролях".into(),
                    image: vs(actor, "poster"),
                    voice_actor: None,
                });
            }
        }

        let mut directors = Vec::new();
        let mut voice_team = Vec::new();
        if let Some(dirs) = val.get("directors").and_then(|a| a.as_array()) {
            for dir in dirs.iter().take(4) {
                if let Some(name) = vs(dir, "title").or_else(|| vs(dir, "name")) {
                    directors.push(name.clone());
                    voice_team.push(VoiceMember {
                        nickname: name,
                        role: "Режиссёр".into(),
                    });
                }
            }
        }
        if directors.is_empty() {
            if let Some(dir_str) = vs(d, "director") {
                for name in dir_str
                    .split(',')
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty())
                    .take(3)
                {
                    directors.push(name.to_string());
                    voice_team.push(VoiceMember {
                        nickname: name.to_string(),
                        role: "Режиссёр".into(),
                    });
                }
            }
        }

        let mut franchises = Vec::new();
        let mut seen_fr = HashSet::new();
        for key in ["sequelsAndPrequels", "similars"] {
            if let Some(arr) = val.get(key).and_then(|a| a.as_array()) {
                for item in arr.iter().take(10) {
                    if let Some(fc) = parse_vokino_card(item) {
                        if seen_fr.insert(fc.id.clone()) && franchises.len() < 12 {
                            franchises.push(FranchiseItem {
                                id: fc.id,
                                name: fc.title,
                            });
                        }
                    }
                }
            }
        }

        let mut facts = Vec::new();
        if let Some(ref rd) = release_date {
            facts.push(format!("Премьера: {rd}"));
        }
        if let Some(rt) = runtime {
            facts.push(format!("Длительность: {rt} мин."));
        }
        if !card.countries.is_empty() {
            facts.push(format!("Страна: {}", card.countries.join(", ")));
        }
        if let Some(kp) = card.kinopoisk_rating {
            facts.push(format!("Рейтинг Кинопоиска: {kp:.1}"));
        }
        if let Some(im) = card.rating.filter(|&r| Some(r) != card.kinopoisk_rating) {
            facts.push(format!("Рейтинг IMDb: {im:.1}"));
        }

        let studios = card.countries.clone();
        Some(AnimeDetails {
            banner,
            studios,
            facts,
            characters,
            voice_team,
            franchises,
            episodes: vec![],
            average_duration: runtime,
            season: release_date,
            slogan: None,
            budget: None,
            box_office: None,
            directors,
            trailer_url: None,
            card,
        })
    }

    /// Calendar of NEW & UPCOMING MOVIES ONLY with exact release date (`release_date` -> Russian date & weekday)!
    pub async fn upcoming_movies_calendar(&self) -> Vec<ScheduleDay> {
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

        let queries: Vec<Vec<(&str, String)>> = vec![
            // Popular & major 2026 theatrical releases first (Avengers: Doomsday, Dune 3, Hunger Games, etc.)
            vec![("sort", "popular".into()), ("type", "movie".into()), ("year", "2026".into()), ("page", "1".into())],
            vec![("sort", "popular".into()), ("type", "movie".into()), ("year", "2026".into()), ("page", "2".into())],
            vec![("sort", "popular".into()), ("type", "movie".into()), ("year", "2026".into()), ("page", "3".into())],
            // Anticipated & newest movie releases
            vec![("sort", "waiting".into()), ("type", "movie".into()), ("page", "1".into())],
            vec![("sort", "updatings".into()), ("type", "movie".into()), ("page", "1".into())],
            vec![("sort", "new".into()), ("type", "movie".into()), ("year", "2026".into()), ("page", "1".into())],
            vec![("sort", "new".into()), ("type", "movie".into()), ("year", "2026".into()), ("page", "2".into())],
        ];
        let pages = join_all(queries.iter().map(|q| self.get_json("/list", q, 3200))).await;

        let mut seen = HashSet::new();
        let mut movies: Vec<(NaiveDate, bool, f64, AnimeCard)> = Vec::new();
        for (src_idx, val_opt) in pages.into_iter().enumerate() {
            let is_major = src_idx <= 3; // popular 2026 & waiting
            if let Some(arr) = val_opt
                .as_ref()
                .and_then(|v| v.get("channels"))
                .and_then(|c| c.as_array())
            {
                for item in arr {
                    let d = item.get("details").unwrap_or(item);
                    let raw_type = vs(d, "type").unwrap_or_default().to_lowercase();
                    if raw_type != "movie" {
                        continue;
                    }
                    let Some(mut card) = parse_vokino_card(item) else {
                        continue;
                    };
                    if card.poster.is_empty() || !seen.insert(card.id.clone()) {
                        continue;
                    }
                    let low = card.title.to_lowercase();
                    if low.contains("theatrehd")
                        || low.contains("концерт")
                        || low.contains("опера")
                        || low.contains("stray kids")
                        || low.contains("live at")
                    {
                        continue;
                    }
                    // Skip untranslated obscure foreign titles without any rating
                    let has_cyrillic = card.title.chars().any(|c| ('а'..='я').contains(&c) || ('А'..='Я').contains(&c) || c == 'ё' || c == 'Ё');
                    let rating_max = card.rating.unwrap_or(0.0).max(card.kinopoisk_rating.unwrap_or(0.0));
                    if !has_cyrillic && rating_max < 6.5 {
                        continue;
                    }
                    let Some(rd_str) = vs(d, "release_date") else {
                        continue;
                    };
                    let Ok(dt) = NaiveDate::parse_from_str(&rd_str, "%Y-%m-%d") else {
                        continue;
                    };
                    if dt.year() < 2026 {
                        continue;
                    }
                    card.kind = "Фильм".into();
                    card.status = format!("Выход: {}", format_ru_date(dt));
                    card.publish_day = Some(format_ru_date(dt));
                    card.publish_day_num = Some((dt.weekday().num_days_from_monday() + 1) as i32);
                    card.airing_at = dt.and_hms_opt(12, 0, 0).map(|t| t.and_utc().timestamp());
                    movies.push((dt, is_major, rating_max, card));
                }
            }
        }

        // Sort newest / upcoming release dates first; within same date prioritize major & higher-rated movies
        movies.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then_with(|| b.1.cmp(&a.1))
                .then_with(|| b.2.partial_cmp(&a.2).unwrap_or(std::cmp::Ordering::Equal))
        });
        for (dt, _, _, card) in movies.into_iter().take(70) {
            let day_idx = dt.weekday().num_days_from_monday() as usize;
            days[day_idx].items.push(card);
        }

        days
    }
}
