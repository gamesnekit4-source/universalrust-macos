use chrono::{Datelike, Local, TimeZone, Utc};
use serde::Deserialize;
use serde_json::json;

use crate::models::{AnimeCard, AnimeExtra, CharacterInfo, ScheduleDay};

const ANILIST_GQL: &str = "https://graphql.anilist.co";

#[derive(Clone)]
pub struct AniListClient {
    http: reqwest::Client,
}

#[derive(Debug, Deserialize)]
struct GqlResp {
    data: Option<GqlData>,
}

#[derive(Debug, Deserialize)]
struct GqlData {
    #[serde(rename = "Media")]
    media: Option<GqlMedia>,
    #[serde(rename = "Page")]
    page: Option<GqlPage>,
}

#[derive(Debug, Deserialize)]
struct GqlPage {
    #[serde(rename = "airingSchedules", default)]
    airing_schedules: Vec<GqlAiring>,
}

#[derive(Debug, Deserialize)]
struct GqlAiring {
    episode: i32,
    #[serde(rename = "airingAt")]
    airing_at: i64,
    media: GqlAiringMedia,
}

#[derive(Debug, Deserialize)]
struct GqlAiringMedia {
    id: i64,
    #[serde(rename = "idMal")]
    id_mal: Option<i64>,
    title: GqlAiringTitle,
    #[serde(rename = "coverImage")]
    cover_image: Option<GqlCover>,
    episodes: Option<i32>,
    #[serde(rename = "averageScore")]
    average_score: Option<i32>,
    format: Option<String>,
    #[serde(rename = "seasonYear")]
    season_year: Option<i32>,
    #[serde(default)]
    genres: Vec<String>,
    #[serde(rename = "isAdult", default)]
    is_adult: bool,
}

#[derive(Debug, Deserialize)]
struct GqlAiringTitle {
    romaji: Option<String>,
    english: Option<String>,
    native: Option<String>,
}

#[derive(Debug, Deserialize)]
struct GqlCover {
    large: Option<String>,
    #[serde(rename = "extraLarge")]
    extra_large: Option<String>,
}

#[derive(Debug, Deserialize)]
struct GqlMedia {
    #[serde(rename = "bannerImage")]
    banner_image: Option<String>,
    source: Option<String>,
    #[serde(rename = "averageScore")]
    average_score: Option<i32>,
    favourites: Option<i32>,
    studios: Option<GqlStudios>,
    characters: Option<GqlCharacters>,
}

#[derive(Debug, Deserialize)]
struct GqlStudios {
    #[serde(default)]
    nodes: Vec<GqlStudioNode>,
}

#[derive(Debug, Deserialize)]
struct GqlStudioNode {
    name: String,
}

#[derive(Debug, Deserialize)]
struct GqlCharacters {
    #[serde(default)]
    edges: Vec<GqlCharEdge>,
}

#[derive(Debug, Deserialize)]
struct GqlCharEdge {
    role: Option<String>,
    #[serde(rename = "voiceActors", default)]
    voice_actors: Vec<GqlVa>,
    node: GqlCharNode,
}

#[derive(Debug, Deserialize)]
struct GqlVa {
    name: Option<GqlName>,
}

#[derive(Debug, Deserialize)]
struct GqlCharNode {
    name: Option<GqlName>,
    image: Option<GqlImage>,
}

#[derive(Debug, Deserialize)]
struct GqlName {
    full: Option<String>,
    native: Option<String>,
}

#[derive(Debug, Deserialize)]
struct GqlImage {
    large: Option<String>,
    medium: Option<String>,
}

fn translate_source(src: &str) -> &'static str {
    match src {
        "MANGA" => "Манга",
        "LIGHT_NOVEL" => "Ранобэ",
        "ORIGINAL" => "Оригинальный сценарий",
        "VISUAL_NOVEL" => "Визуальная новелла",
        "VIDEO_GAME" => "Видеоигра",
        "WEB_NOVEL" => "Веб-новелла",
        "NOVEL" => "Роман",
        _ => "Другой первоисточник",
    }
}

fn translate_role(role: &str) -> String {
    match role {
        "MAIN" => "Главный герой".to_string(),
        "SUPPORTING" => "Второстепенный".to_string(),
        _ => "Персонаж".to_string(),
    }
}

fn translate_genre_en(g: &str) -> String {
    match g {
        "Action" => "Экшен",
        "Adventure" => "Приключения",
        "Comedy" => "Комедия",
        "Drama" => "Драма",
        "Fantasy" => "Фэнтези",
        "Horror" => "Ужасы",
        "Mystery" => "Детектив",
        "Psychological" => "Психологическое",
        "Romance" => "Романтика",
        "Sci-Fi" => "Фантастика",
        "Slice of Life" => "Повседневность",
        "Sports" => "Спорт",
        "Supernatural" => "Сверхъестественное",
        "Thriller" => "Триллер",
        "Mecha" => "Меха",
        "Music" => "Музыка",
        other => other,
    }
    .to_string()
}

fn map_media(media: GqlMedia) -> AnimeExtra {
    let studios = media
        .studios
        .map(|s| s.nodes.into_iter().map(|n| n.name).collect())
        .unwrap_or_default();

    let characters = media
        .characters
        .map(|c| {
            c.edges
                .into_iter()
                .filter_map(|edge| {
                    let name = edge.node.name.as_ref()?.full.clone()?;
                    let native_name = edge.node.name.and_then(|n| n.native);
                    let image = edge.node.image.and_then(|i| i.large.or(i.medium));
                    let voice_actor = edge
                        .voice_actors
                        .first()
                        .and_then(|va| va.name.as_ref())
                        .and_then(|n| n.full.clone());
                    Some(CharacterInfo {
                        name,
                        native_name,
                        role: translate_role(edge.role.as_deref().unwrap_or("")),
                        image,
                        voice_actor,
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    let mut facts = Vec::new();
    if let Some(src) = media.source {
        facts.push(format!("Первоисточник: {}", translate_source(&src)));
    }
    if let Some(score) = media.average_score {
        facts.push(format!("Оценка AniList: {score}%"));
    }
    if let Some(favs) = media.favourites {
        if favs > 0 {
            facts.push(format!("В избранном AniList: {favs} чел."));
        }
    }

    AnimeExtra {
        banner: media.banner_image,
        studios,
        characters,
        facts,
    }
}

const MEDIA_FIELDS: &str = r#"
    bannerImage
    source
    averageScore
    favourites
    studios(isMain: true) {
      nodes { name }
    }
    characters(perPage: 16, sort: [ROLE, FAVOURITES_DESC]) {
      edges {
        role
        voiceActors(language: JAPANESE) {
          name { full }
        }
        node {
          name { full native }
          image { large medium }
        }
      }
    }
"#;

impl AnimeExtra {
    pub fn empty() -> Self {
        Self {
            banner: None,
            studios: vec![],
            characters: vec![],
            facts: vec![],
        }
    }
}

impl AniListClient {
    pub fn new(http: reqwest::Client) -> Self {
        Self { http }
    }
    pub async fn alternate_titles(&self,search:&str)->Vec<String>{
        let query=r#"query ($search:String){Media(search:$search,type:ANIME){title{romaji english native} synonyms}}"#;
        let Ok(response)=self.http.post(ANILIST_GQL).json(&json!({"query":query,"variables":{"search":search}}))
            .timeout(std::time::Duration::from_secs(5)).send().await else{return vec![]};
        let Ok(data)=response.json::<serde_json::Value>().await else{return vec![]};
        let media=&data["data"]["Media"];
        let mut titles=vec![];
        for key in ["romaji","english","native"]{
            if let Some(title)=media["title"][key].as_str(){
                if !title.eq_ignore_ascii_case(search)&&!titles.iter().any(|v:&String|v.eq_ignore_ascii_case(title)){titles.push(title.to_owned())}
            }
        }
        if let Some(synonyms)=media["synonyms"].as_array(){
            for entry in synonyms{
                if let Some(title)=entry.as_str(){
                    if !title.eq_ignore_ascii_case(search)&&!titles.iter().any(|v:&String|v.eq_ignore_ascii_case(title)){titles.push(title.to_owned())}
                }
            }
        }
        titles.truncate(4);
        titles
    }

    async fn run_media_query(&self, body: serde_json::Value) -> AnimeExtra {
        let Ok(resp) = self
            .http
            .post(ANILIST_GQL)
            .json(&body)
            .timeout(std::time::Duration::from_secs(5))
            .send()
            .await
        else {
            return AnimeExtra::empty();
        };

        if !resp.status().is_success() {
            return AnimeExtra::empty();
        }

        let Ok(parsed) = resp.json::<GqlResp>().await else {
            return AnimeExtra::empty();
        };

        match parsed.data.and_then(|d| d.media) {
            Some(m) => map_media(m),
            None => AnimeExtra::empty(),
        }
    }

    pub async fn enrich_by_mal_id(&self, mal_id: i64) -> AnimeExtra {
        let query = format!(
            "query ($idMal: Int) {{ Media(idMal: $idMal, type: ANIME) {{ {MEDIA_FIELDS} }} }}"
        );
        self.run_media_query(json!({
            "query": query,
            "variables": { "idMal": mal_id }
        }))
        .await
    }

    pub async fn enrich_by_search(&self, search: &str) -> AnimeExtra {
        let trimmed = search.trim();
        if trimmed.is_empty() {
            return AnimeExtra::empty();
        }
        let query = format!(
            "query ($search: String) {{ Media(search: $search, type: ANIME) {{ {MEDIA_FIELDS} }} }}"
        );
        self.run_media_query(json!({
            "query": query,
            "variables": { "search": trimmed }
        }))
        .await
    }

    /// Real current-season 7-day airing schedule straight from AniList `airingSchedules`!
    pub async fn airing_schedule_week(&self) -> Vec<ScheduleDay> {
        let now = Utc::now().timestamp();
        let start = now - 6 * 3600;
        let end = now + 7 * 86400;

        let query = r#"
            query ($s: Int, $e: Int, $page: Int) {
              Page(page: $page, perPage: 50) {
                airingSchedules(airingAt_greater: $s, airingAt_lesser: $e, sort: TIME) {
                  episode
                  airingAt
                  media {
                    id
                    idMal
                    title { romaji english native }
                    coverImage { extraLarge large }
                    episodes
                    averageScore
                    format
                    seasonYear
                    genres
                    isAdult
                  }
                }
              }
            }
        "#;

        // Fetch 2 pages in parallel (~100 real currently airing episodes across the week)
        let f1 = self
            .http
            .post(ANILIST_GQL)
            .json(&json!({ "query": query, "variables": { "s": start, "e": end, "page": 1 } }))
            .timeout(std::time::Duration::from_secs(7))
            .send();
        let f2 = self
            .http
            .post(ANILIST_GQL)
            .json(&json!({ "query": query, "variables": { "s": start, "e": end, "page": 2 } }))
            .timeout(std::time::Duration::from_secs(7))
            .send();

        let (r1, r2) = tokio::join!(f1, f2);
        let mut all_entries = Vec::new();
        for res in [r1, r2] {
            if let Ok(resp) = res {
                if resp.status().is_success() {
                    if let Ok(parsed) = resp.json::<GqlResp>().await {
                        if let Some(p) = parsed.data.and_then(|d| d.page) {
                            all_entries.extend(p.airing_schedules);
                        }
                    }
                }
            }
        }

        let day_names = [
            (1, "Понедельник"),
            (2, "Вторник"),
            (3, "Среда"),
            (4, "Четверг"),
            (5, "Пятница"),
            (6, "Суббота"),
            (7, "Воскресенье"),
        ];

        let mut days: Vec<ScheduleDay> = day_names
            .iter()
            .map(|(num, name)| ScheduleDay {
                day_num: *num,
                day_name: (*name).to_string(),
                items: vec![],
            })
            .collect();

        let mut seen = std::collections::HashSet::new();
        for entry in all_entries {
            if entry.media.is_adult {
                continue;
            }
            let dedup_key = (entry.media.id, entry.episode);
            if !seen.insert(dedup_key) {
                continue;
            }

            let dt_local = Local
                .timestamp_opt(entry.airing_at, 0)
                .single()
                .unwrap_or_else(Local::now);
            let day_num = dt_local.weekday().num_days_from_monday() as i32 + 1; // 1..7
            let day_idx = (day_num - 1).clamp(0, 6) as usize;

            let title = entry
                .media
                .title
                .english
                .clone()
                .or_else(|| entry.media.title.romaji.clone())
                .or_else(|| entry.media.title.native.clone())
                .unwrap_or_else(|| format!("Anime #{}", entry.media.id));
            let title_en = entry.media.title.romaji.clone().or(entry.media.title.english);
            let poster = entry
                .media
                .cover_image
                .and_then(|c| c.extra_large.or(c.large))
                .unwrap_or_default();

            let card_id = entry
                .media
                .id_mal
                .map(|m| format!("mal:{m}"))
                .unwrap_or_else(|| format!("anilist:{}", entry.media.id));

            let day_name = days[day_idx].day_name.clone();
            days[day_idx].items.push(AnimeCard {
                id: card_id,
                aniliberty_id: None,
                shikimori_id: entry.media.id_mal,
                mal_id: entry.media.id_mal,
                title,
                title_en,
                poster,
                year: entry.media.season_year,
                kind: entry.media.format.unwrap_or_else(|| "TV".to_string()),
                status: "Онгоинг".to_string(),
                is_ongoing: true,
                rating: entry.media.average_score.map(|s| (s as f64) / 10.0),
                shikimori_rating: None,
                episodes_total: entry.media.episodes,
                episodes_aired: Some((entry.episode - 1).max(0)),
                age_rating: None,
                genres: entry
                    .media
                    .genres
                    .iter()
                    .map(|g| translate_genre_en(g))
                    .collect(),
                description: None,
                publish_day: Some(day_name),
                publish_day_num: Some(day_num),
                source: "season".to_string(),
                airing_at: Some(entry.airing_at),
                next_episode: Some(entry.episode),
            });
        }

        days
    }
}
