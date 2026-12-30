use std::collections::BTreeMap;
use std::time::Duration;

use serde::Deserialize;

use crate::models::{EpisodeInfo, TranslationOption};

const YUMMY_BASE: &str = "https://api.yani.tv";

#[derive(Clone)]
pub struct YummyClient {
    http: reqwest::Client,
}

impl YummyClient {
    pub fn new(http: reqwest::Client) -> Self {
        Self { http }
    }

    async fn search_candidates(&self, app_id:&str, query: &str) -> Vec<YummySearchItem> {
        let q = query.trim();
        if q.is_empty() {
            return vec![];
        }
        let resp = match self
            .http
            .get(format!("{YUMMY_BASE}/anime"))
            .query(&[("q", q), ("limit", "10")])
            .header("X-Application", app_id)
            .header("Lang", "ru")
            .timeout(Duration::from_secs(5))
            .send()
            .await
        {
            Ok(r) if r.status().is_success() => r,
            _ => return vec![],
        };

        resp.json::<YummyResp<Vec<YummySearchItem>>>()
            .await
            .map(|r| r.response)
            .unwrap_or_default()
    }

    /// Fetches working third-party players (CVH & Aksor) from YummyAnime public API.
    /// Runs in parallel with Kodik & AnimeVost with tight timeouts so it never slows down page loads.
    pub async fn find_players(
        &self,
        app_id:&str,
        shikimori_id: Option<i64>,
        title_ru: &str,
        title_en: Option<&str>,
    ) -> Vec<TranslationOption> {
        let mut candidates = self.search_candidates(app_id, title_ru).await;
        let has_exact_shiki = shikimori_id
            .map(|sid| {
                candidates
                    .iter()
                    .any(|c| c.remote_ids.as_ref().and_then(|r| r.shikimori_id) == Some(sid))
            })
            .unwrap_or(false);

        if !has_exact_shiki {
            if let Some(en) = title_en.filter(|s| !s.trim().is_empty()) {
                let extra = self.search_candidates(app_id, en).await;
                for item in extra {
                    if !candidates.iter().any(|c| c.anime_id == item.anime_id) {
                        candidates.push(item);
                    }
                }
            }
        }

        if candidates.is_empty() {
            return vec![];
        }

        let norm_ru = normalize(title_ru);
        let norm_en = title_en.map(normalize).unwrap_or_default();

        // Pick the best match: prefer exact shikimori_id, otherwise strong title match
        let chosen = shikimori_id
            .and_then(|sid| {
                candidates
                    .iter()
                    .find(|c| c.remote_ids.as_ref().and_then(|r| r.shikimori_id) == Some(sid))
            })
            .or_else(|| {
                candidates.iter().find(|c| {
                    let t = normalize(&c.title);
                    !t.is_empty()
                        && (t == norm_ru
                            || (!norm_en.is_empty() && t == norm_en)
                            || (norm_ru.len() >= 5 && t.contains(&norm_ru)))
                })
            });

        let Some(anime) = chosen else {
            return vec![];
        };

        let resp = match self
            .http
            .get(format!("{YUMMY_BASE}/anime/{}/videos", anime.anime_id))
            .header("X-Application", app_id)
            .header("Lang", "ru")
            .timeout(Duration::from_secs(6))
            .send()
            .await
        {
            Ok(r) if r.status().is_success() => r,
            _ => return vec![],
        };

        let videos = match resp.json::<YummyResp<Vec<YummyVideo>>>().await {
            Ok(v) => v.response,
            Err(_) => return vec![],
        };

        // Group by (provider_key, dubbing) for Alloha, CVH & Aksor
        let mut grouped: BTreeMap<(String, String), BTreeMap<i32, EpisodeInfo>> = BTreeMap::new();

        for v in videos {
            let player_raw = v.data.player.trim().to_lowercase();
            let provider = if player_raw.contains("alloha") {
                "alloha"
            } else if player_raw.contains("cvh") {
                "cvh"
            } else if player_raw.contains("aksor") {
                "aksor"
            } else {
                continue;
            };

            let raw_url = v.iframe_url.trim();
            if raw_url.is_empty() {
                continue;
            }
            let embed = if raw_url.starts_with("//") {
                format!("https:{raw_url}")
            } else if raw_url.starts_with("http://") {
                raw_url.replacen("http://", "https://", 1)
            } else {
                raw_url.to_string()
            };

            // Only accept verified embeddable hosts
            if provider == "alloha" && !embed.to_lowercase().contains("alloha") {
                continue;
            }
            if provider == "cvh" && !embed.contains("iframeCVH") {
                continue;
            }
            if provider == "aksor" && !embed.contains("aksor") {
                continue;
            }

            let ep_num = v
                .number
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|n| *n > 0.0 && *n < 5000.0)
                .unwrap_or(1.0);
            let ep_key = (ep_num * 10.0).round() as i32;

            let dub = v.data.dubbing.trim().to_string();
            let clean_dub = if dub.is_empty() {
                "Русская озвучка".to_string()
            } else {
                dub
            };

            let eps = grouped
                .entry((provider.to_string(), clean_dub))
                .or_default();

            eps.entry(ep_key).or_insert_with(|| EpisodeInfo {
                number: ep_num,
                title: format!("Серия {}", format_ep(ep_num)),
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
                embed_url: Some(embed),
            });
        }

        let mut options: Vec<TranslationOption> = grouped
            .into_iter()
            .filter(|(_, eps)| !eps.is_empty())
            .enumerate()
            .map(|(idx, ((provider, dub), eps_map))| {
                let episodes: Vec<EpisodeInfo> = eps_map.into_values().collect();
                let is_sub = dub.to_lowercase().contains("субтитр");
                let label_prefix = if provider == "alloha" {
                    "Alloha"
                } else if provider == "aksor" {
                    "Aksor"
                } else {
                    "CVH"
                };
                let short_dub = dub
                    .trim_start_matches("Озвучка ")
                    .trim_start_matches("Дубляж ")
                    .trim();
                let title = if short_dub.is_empty() {
                    format!("{label_prefix} • {dub}")
                } else {
                    format!("{label_prefix} • {short_dub}")
                };
                let first_embed = episodes.first().and_then(|e| e.embed_url.clone());

                TranslationOption {
                    id: format!("{}-{}-{}", provider, anime.anime_id, idx),
                    provider: provider.clone(),
                    title,
                    kind: if is_sub {
                        "subtitles".to_string()
                    } else {
                        "voice".to_string()
                    },
                    quality: if provider == "alloha" {
                        "1080p Alloha".to_string()
                    } else if provider == "aksor" {
                        "1080p Aksor".to_string()
                    } else {
                        "720p CVH".to_string()
                    },
                    episodes_count: episodes.len() as i32,
                    embed_url: first_embed,
                    episodes,
                }
            })
            .collect();

        // Prioritize fullest CVH/Aksor options so the translation picker stays clean & snappy
        options.sort_by(|a, b| {
            b.episodes_count
                .cmp(&a.episodes_count)
                .then_with(|| a.provider.cmp(&b.provider))
        });
        
        options
    }
}

fn format_ep(n: f64) -> String {
    if (n.fract()).abs() < 0.001 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

fn normalize(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() {
                c
            } else {
                ' '
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

#[derive(Debug, Deserialize)]
struct YummyResp<T> {
    response: T,
}

#[derive(Debug, Deserialize)]
struct YummySearchItem {
    anime_id: i64,
    #[serde(default)]
    title: String,
    remote_ids: Option<YummyRemoteIds>,
}

#[derive(Debug, Deserialize)]
struct YummyRemoteIds {
    shikimori_id: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct YummyVideo {
    #[serde(default)]
    number: String,
    #[serde(default)]
    iframe_url: String,
    data: YummyVideoData,
}

#[derive(Debug, Deserialize)]
struct YummyVideoData {
    #[serde(default)]
    player: String,
    #[serde(default)]
    dubbing: String,
}
