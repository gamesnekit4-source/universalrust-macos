use serde::Deserialize;

use crate::error::{AppError, AppResult};
use crate::models::{
    AnimeCard, AnimeDetails, CatalogPage, EpisodeInfo, FranchiseItem, GenreInfo, ScheduleDay,
    TimeSkip, VoiceMember,
};

const BASE_URL: &str = "https://aniliberty.top/api/v1";
const HOST_URL: &str = "https://aniliberty.top";

#[derive(Clone)]
pub struct AniLibertyClient {
    http: reqwest::Client,
}

#[derive(Debug, Deserialize)]
struct AlNamed {
    #[serde(default)]
    value: Option<serde_json::Value>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    label: Option<String>,
}

#[derive(Debug, Deserialize)]
struct AlName {
    #[serde(default)]
    main: String,
    #[serde(default)]
    english: Option<String>,
}

#[derive(Debug, Deserialize)]
struct AlExternal {
    #[serde(default)]
    votes: Option<u64>,
    #[serde(default)]
    id: Option<i64>,
    #[serde(default)]
    rating: Option<f64>,
}

#[derive(Debug, Deserialize)]
struct AlRating {
    #[serde(default)]
    average: Option<f64>,
}

#[derive(Debug, Deserialize)]
struct AlPosterInner {
    #[serde(default)]
    src: Option<String>,
    #[serde(default)]
    preview: Option<String>,
    #[serde(default)]
    thumbnail: Option<String>,
}

#[derive(Debug, Deserialize)]
struct AlPoster {
    #[serde(default)]
    src: Option<String>,
    #[serde(default)]
    preview: Option<String>,
    #[serde(default)]
    optimized: Option<AlPosterInner>,
}

#[derive(Debug, Deserialize)]
struct AlGenre {
    id: i64,
    name: String,
}

#[derive(Debug, Deserialize)]
struct AlSkip {
    #[serde(default)]
    start: Option<f64>,
    #[serde(default)]
    stop: Option<f64>,
}

#[derive(Debug, Deserialize)]
struct AlEpisode {
    #[serde(default)]
    ordinal: f64,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    preview: Option<AlPoster>,
    #[serde(default)]
    duration: Option<i64>,
    #[serde(default)]
    opening: Option<AlSkip>,
    #[serde(default)]
    ending: Option<AlSkip>,
    #[serde(default)]
    hls_480: Option<String>,
    #[serde(default)]
    hls_720: Option<String>,
    #[serde(default)]
    hls_1080: Option<String>,
}

#[derive(Debug, Deserialize)]
struct AlRelease {
    id: i64,
    #[serde(rename = "type", default)]
    kind: Option<AlNamed>,
    #[serde(default)]
    year: Option<i32>,
    name: AlName,
    #[serde(default)]
    season: Option<AlNamed>,
    #[serde(default)]
    shikimori: Option<AlExternal>,
    #[serde(default)]
    mal: Option<AlExternal>,
    #[serde(default)]
    rating: Option<AlRating>,
    #[serde(default)]
    poster: Option<AlPoster>,
    #[serde(default)]
    is_ongoing: bool,
    #[serde(default)]
    age_rating: Option<AlNamed>,
    #[serde(default)]
    publish_day: Option<AlNamed>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    episodes_total: Option<i32>,
    #[serde(default)]
    average_duration_of_episode: Option<i32>,
    #[serde(default)]
    genres: Vec<AlGenre>,
    #[serde(default)]
    episodes: Vec<AlEpisode>,
    #[serde(default)]
    latest_episode: Option<AlEpisode>,
}

#[derive(Debug, Deserialize)]
struct AlPagination {
    #[serde(default)]
    total: u32,
    #[serde(default = "default_one")]
    current_page: u32,
    #[serde(default = "default_one")]
    total_pages: u32,
}

fn default_one() -> u32 {
    1
}

#[derive(Debug, Deserialize)]
struct AlMeta {
    pagination: AlPagination,
}

#[derive(Debug, Deserialize)]
struct AlCatalogResp {
    #[serde(default)]
    data: Vec<AlRelease>,
    meta: Option<AlMeta>,
}

#[derive(Debug, Deserialize)]
struct AlScheduleEntry {
    release: AlRelease,
}

#[derive(Debug, Deserialize)]
struct AlMember {
    #[serde(default)]
    nickname: String,
    #[serde(default)]
    role: Option<AlNamed>,
}

#[derive(Debug, Deserialize)]
struct AlFranchise {
    id: String,
    name: String,
}

fn resolve_image(poster: &Option<AlPoster>) -> String {
    let Some(p) = poster else {
        return String::new();
    };
    let path = p
        .optimized
        .as_ref()
        .and_then(|o| {
            o.src
                .as_deref()
                .or(o.preview.as_deref())
                .or(o.thumbnail.as_deref())
        })
        .or(p.src.as_deref())
        .or(p.preview.as_deref())
        .unwrap_or("");
    if path.is_empty() {
        String::new()
    } else if path.starts_with("http") {
        path.to_string()
    } else {
        format!("{HOST_URL}{path}")
    }
}

fn map_episode(ep: &AlEpisode) -> EpisodeInfo {
    let title = ep
        .name
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .map(|s| s.to_string())
        .unwrap_or_else(|| format!("Серия {}", ep.ordinal));

    let opening = ep.opening.as_ref().and_then(|o| {
        if o.start.is_some() && o.stop.is_some() {
            Some(TimeSkip {
                start: o.start,
                stop: o.stop,
            })
        } else {
            None
        }
    });

    let ending = ep.ending.as_ref().and_then(|e| {
        if e.start.is_some() && e.stop.is_some() {
            Some(TimeSkip {
                start: e.start,
                stop: e.stop,
            })
        } else {
            None
        }
    });

    let preview = resolve_image(&ep.preview);

    EpisodeInfo {
        number: ep.ordinal,
        title,
        preview: if preview.is_empty() {
            None
        } else {
            Some(preview)
        },
        duration: ep.duration,
        opening,
        ending,
        hls_480: ep.hls_480.clone(),
        hls_720: ep.hls_720.clone(),
        hls_1080: ep.hls_1080.clone(),
        hls_4k: None,
        mp4_480: None,
        mp4_720: None,
        embed_url: None,
    }
}

fn map_release_card(r: &AlRelease) -> AnimeCard {
    let kind_val = r
        .kind
        .as_ref()
        .and_then(|k| {
            k.description.clone().or_else(|| {
                k.value
                    .as_ref()
                    .and_then(|v| v.as_str().map(|s| s.to_string()))
            })
        })
        .unwrap_or_else(|| "TV".to_string());

    let episodes_aired = if !r.episodes.is_empty() {
        Some(r.episodes.len() as i32)
    } else {
        r.latest_episode.as_ref().map(|e| e.ordinal as i32)
    };

    let rating = r.shikimori.as_ref().and_then(|v|v.rating)
        .filter(|v| *v>0.0 && *v<=10.0)
        .or_else(||r.rating.as_ref().and_then(|v|v.average).filter(|v| *v>0.0 && *v<=10.0));

    let publish_day = r.publish_day.as_ref().and_then(|d| d.description.clone());
    let publish_day_num = r
        .publish_day
        .as_ref()
        .and_then(|d| d.value.as_ref())
        .and_then(|v| v.as_i64())
        .map(|n| n as i32);

    AnimeCard {
        id: r.id.to_string(),
        aniliberty_id: Some(r.id),
        shikimori_id: r.shikimori.as_ref().and_then(|s| s.id),
        mal_id: r.mal.as_ref().and_then(|m| m.id),
        title: r.name.main.clone(),
        title_en: r.name.english.clone(),
        poster: resolve_image(&r.poster),
        year: r.year,
        kind: kind_val,
        status: if r.is_ongoing {
            "Онгоинг".to_string()
        } else {
            "Вышел".to_string()
        },
        is_ongoing: r.is_ongoing,
        rating,
        shikimori_rating: r.shikimori.as_ref().and_then(|s| s.rating),
        episodes_total: r.episodes_total,
        episodes_aired,
        age_rating: r.age_rating.as_ref().and_then(|a| a.label.clone()),
        genres: r.genres.iter().map(|g| g.name.clone()).collect(),
        description: r.description.clone(),
        publish_day,
        publish_day_num,
        source: "aniliberty".to_string(),
        airing_at: None,
        next_episode: None,
    }
}

#[derive(Debug, Default)]
pub struct CatalogFilter {
    pub page: u32,
    pub limit: u32,
    pub genre_id: Option<i64>,
    pub kind: Option<String>,
    pub status: Option<String>,
    pub year: Option<i32>,
    pub season: Option<String>,
    pub age_rating: Option<String>,
    pub sorting: Option<String>,
}

#[derive(serde::Serialize,Deserialize)]
pub struct Ranked {
    pub card: AnimeCard,
    votes: u64,
    genres: Vec<i64>,
    kind: Option<serde_json::Value>,
    age: Option<serde_json::Value>
}
pub fn ranked_page(mut all:Vec<Ranked>, f:&CatalogFilter)->CatalogPage{
    let matches=|filter:&Option<String>,attr:&Option<serde_json::Value>| match filter.as_deref(){
        None | Some("all"|"")=>true, Some(v)=>attr.as_ref().and_then(|a|a.as_str())==Some(v)
    };
    all.retain(|r| f.genre_id.map_or(true,|g|r.genres.contains(&g)) &&
      f.year.map_or(true,|y|r.card.year==Some(y)) && matches(&f.kind,&r.kind) && matches(&f.age_rating,&r.age) &&
      match f.status.as_deref(){Some("ongoing")=>r.card.is_ongoing,Some("released")=>!r.card.is_ongoing,_=>true});
    all.sort_by(|a,b|{
        let score=b.card.rating.partial_cmp(&a.card.rating).unwrap_or(std::cmp::Ordering::Equal);
        let votes=b.votes.cmp(&a.votes);
        if f.sorting.as_deref()==Some("RATING_DESC"){score.then(votes)}else{votes.then(score)}
    });
    let total=all.len() as u32;
    let limit=f.limit.clamp(1,50);
    let total_pages=total.div_ceil(limit).max(1);
    let page=f.page.clamp(1,total_pages);
    let items=all.into_iter().skip(((page-1)*limit) as usize).take(limit as usize).map(|r|r.card).collect();
    CatalogPage{items,page,total_pages,total}
}

impl AniLibertyClient {
    async fn ranking_batch(&self,page:u32)->AppResult<AlCatalogResp>{
        let url=format!("{BASE_URL}/anime/catalog/releases?page={page}&limit=50");
        for attempt in 0..2 {
            let res=self.http.get(&url).timeout(std::time::Duration::from_secs(7)).send().await.and_then(|r|r.error_for_status());
            match res {
                Ok(r)=>return Ok(r.json().await?),
                Err(e) if attempt==1=>return Err(e.into()),
                _=>tokio::time::sleep(std::time::Duration::from_millis(500)).await
            }
        }
        unreachable!()
    }
    pub async fn ranking(&self)->AppResult<Vec<Ranked>>{
        use futures_util::{stream,StreamExt,TryStreamExt};
        let first=self.ranking_batch(1).await?;
        let n=first.meta.map(|m|m.pagination.total_pages).unwrap_or(1);
        let rest:Vec<_>=stream::iter(2..=n).map(|i|self.ranking_batch(i)).buffered(8).try_collect().await?;
        let mut ids=std::collections::HashSet::new();
        Ok(first.data.into_iter().chain(rest.into_iter().flat_map(|b|b.data))
          .filter(|r|ids.insert(r.id)).map(|r| Ranked{
            card:map_release_card(&r),
            votes:r.shikimori.as_ref().and_then(|v|v.votes).unwrap_or(0),
            genres:r.genres.iter().map(|g|g.id).collect(),kind:r.kind.and_then(|v|v.value),age:r.age_rating.and_then(|v|v.value)
          }).collect())
    }

    pub fn new(http: reqwest::Client) -> Self {
        Self { http }
    }

    pub async fn catalog(&self, filter: &CatalogFilter) -> AppResult<CatalogPage> {
        let page = filter.page.max(1);
        let limit = filter.limit.clamp(1, 50);
        let mut params: Vec<(String, String)> = vec![
            ("page".into(), page.to_string()),
            ("limit".into(), limit.to_string()),
        ];

        if let Some(g) = filter.genre_id {
            params.push(("f[genres]".into(), g.to_string()));
        }
        if let Some(ref k) = filter.kind {
            if !k.is_empty() && k != "all" {
                params.push(("f[types]".into(), k.to_uppercase()));
            }
        }
        if let Some(ref s) = filter.status {
            match s.as_str() {
                "ongoing" | "IS_ONGOING" => {
                    params.push(("f[publish_statuses]".into(), "IS_ONGOING".into()));
                }
                "released" | "completed" | "IS_NOT_ONGOING" => {
                    params.push(("f[publish_statuses]".into(), "IS_NOT_ONGOING".into()));
                }
                _ => {}
            }
        }
        if let Some(y) = filter.year {
            params.push(("f[years][from_year]".into(), y.to_string()));
            params.push(("f[years][to_year]".into(), y.to_string()));
        }
        if let Some(ref season) = filter.season {
            if matches!(season.as_str(),"winter"|"spring"|"summer"|"autumn"){
                params.push(("f[seasons]".into(),season.clone()));
            }
        }
        if let Some(ref age) = filter.age_rating {
            if !age.is_empty() && age != "all" {
                params.push(("f[age_ratings]".into(), age.clone()));
            }
        }
        let sort_val = match filter.sorting.as_deref() {
            Some("rating") | Some("RATING_DESC") => "RATING_DESC",
            Some("year") | Some("YEAR_DESC") => "YEAR_DESC",
            Some("oldest") | Some("YEAR_ASC") => "YEAR_ASC",
            _ => "FRESH_AT_DESC",
        };
        params.push(("f[sorting]".into(), sort_val.into()));

        let resp = self
            .http
            .get(format!("{BASE_URL}/anime/catalog/releases"))
            .query(&params)
            .send()
            .await?;

        if !resp.status().is_success() {
            return Err(AppError::Provider(format!(
                "AniLiberty вернул статус {}",
                resp.status()
            )));
        }

        let parsed: AlCatalogResp = resp.json().await?;
        let items = parsed.data.iter().map(map_release_card).collect();
        let (current_page, total_pages, total) = match parsed.meta {
            Some(m) => (
                m.pagination.current_page,
                m.pagination.total_pages,
                m.pagination.total,
            ),
            None => (page, 1, 0),
        };

        Ok(CatalogPage {
            page: current_page,
            total_pages,
            total,
            items,
        })
    }

    pub async fn search(&self, query: &str) -> AppResult<Vec<AnimeCard>> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Ok(vec![]);
        }
        let resp = self
            .http
            .get(format!("{BASE_URL}/app/search/releases"))
            .query(&[("query", trimmed)])
            .send()
            .await?;

        if !resp.status().is_success() {
            return Err(AppError::Provider(format!(
                "AniLiberty search вернул статус {}",
                resp.status()
            )));
        }

        let releases: Vec<AlRelease> = resp.json().await?;
        Ok(releases.iter().map(map_release_card).collect())
    }

    pub async fn release_details(&self, id: i64) -> AppResult<AnimeDetails> {
        let release_fut = self
            .http
            .get(format!("{BASE_URL}/anime/releases/{id}"))
            .send();
        let members_fut = self
            .http
            .get(format!("{BASE_URL}/anime/releases/{id}/members"))
            .send();
        let franchises_fut = self
            .http
            .get(format!("{BASE_URL}/anime/franchises/release/{id}"))
            .send();

        let (release_res, members_res, franchises_res) =
            tokio::join!(release_fut, members_fut, franchises_fut);

        let resp = release_res?;
        if resp.status() == reqwest::StatusCode::NOT_FOUND {
            return Err(AppError::NotFound(format!("Релиз #{id} не найден")));
        }
        if !resp.status().is_success() {
            return Err(AppError::Provider(format!(
                "AniLiberty release #{id} вернул {}",
                resp.status()
            )));
        }
        let release: AlRelease = resp.json().await?;

        let voice_team: Vec<VoiceMember> = match members_res {
            Ok(r) if r.status().is_success() => r
                .json::<Vec<AlMember>>()
                .await
                .unwrap_or_default()
                .into_iter()
                .map(|m| VoiceMember {
                    nickname: m.nickname,
                    role: m
                        .role
                        .and_then(|rl| rl.description)
                        .unwrap_or_else(|| "Озвучка".into()),
                })
                .collect(),
            _ => vec![],
        };

        let franchises: Vec<FranchiseItem> = match franchises_res {
            Ok(r) if r.status().is_success() => r
                .json::<Vec<AlFranchise>>()
                .await
                .unwrap_or_default()
                .into_iter()
                .map(|f| FranchiseItem {
                    id: f.id,
                    name: f.name,
                })
                .collect(),
            _ => vec![],
        };

        let card = map_release_card(&release);
        let mut episodes: Vec<EpisodeInfo> = release.episodes.iter().map(map_episode).collect();
        episodes.sort_by(|a, b| {
            a.number
                .partial_cmp(&b.number)
                .unwrap_or(std::cmp::Ordering::Equal)
        });

        let season = release.season.and_then(|s| s.description);

        let mut facts = Vec::new();
        if let Some(ref s) = season {
            if let Some(y) = card.year {
                facts.push(format!("Сезон выхода: {s} {y}"));
            }
        }
        if let Some(d) = release.average_duration_of_episode {
            if d > 0 {
                facts.push(format!("Средняя длительность серии: ~{d} мин."));
            }
        }
        if let Some(ref day) = card.publish_day {
            if card.is_ongoing {
                facts.push(format!("Новые серии выходят по: {day}"));
            }
        }
        if let Some(shiki) = card.shikimori_rating {
            facts.push(format!("Рейтинг Shikimori: {shiki:.2}"));
        }

        Ok(AnimeDetails {
            card,
            banner: None,
            studios: vec![],
            facts,
            characters: vec![],
            voice_team,
            franchises,
            episodes,
            average_duration: release.average_duration_of_episode,
            season,
        })
    }

    pub async fn schedule_week(&self) -> AppResult<Vec<ScheduleDay>> {
        let resp = self
            .http
            .get(format!("{BASE_URL}/anime/schedule/week"))
            .send()
            .await?;

        if !resp.status().is_success() {
            return Err(AppError::Provider(format!(
                "AniLiberty schedule вернул {}",
                resp.status()
            )));
        }

        let entries: Vec<AlScheduleEntry> = resp.json().await?;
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

        for entry in entries {
            let card = map_release_card(&entry.release);
            let day_idx = card.publish_day_num.unwrap_or(1).clamp(1, 7) as usize - 1;
            days[day_idx].items.push(card);
        }

        Ok(days)
    }

    pub async fn genres(&self) -> AppResult<Vec<GenreInfo>> {
        let resp = self
            .http
            .get(format!("{BASE_URL}/anime/catalog/references/genres"))
            .send()
            .await?;

        if !resp.status().is_success() {
            return Err(AppError::Provider(format!(
                "AniLiberty genres вернул {}",
                resp.status()
            )));
        }

        let list: Vec<AlGenre> = resp.json().await?;
        Ok(list
            .into_iter()
            .map(|g| GenreInfo {
                id: g.id,
                name: g.name,
            })
            .collect())
    }
}
