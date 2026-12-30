use std::time::Duration;

use serde::Deserialize;

use crate::models::{EpisodeInfo, TranslationOption};

const ANIMEVOST_BASE: &str = "https://api.animetop.info/v1";

#[derive(Clone)]
pub struct AnimeVostClient {
    http: reqwest::Client,
}

#[derive(Debug, Deserialize)]
struct VostSearchResp {
    #[serde(default)]
    data: Vec<VostItem>,
}

#[derive(Debug, Deserialize)]
struct VostItem {
    id: i64,
    #[serde(default)]
    title: String,
}

#[derive(Debug, Deserialize)]
struct VostPlaylistItem {
    #[serde(default)]
    name: String,
    #[serde(default)]
    hd: Option<String>,
    #[serde(default)]
    std: Option<String>,
    #[serde(default)]
    preview: Option<String>,
}

fn extract_episode_number(name: &str, fallback_idx: usize) -> f64 {
    // Parse leading digits from strings like "1 серия", "12 серия (OVA)", "Серия 5"
    let mut digits = String::new();
    for ch in name.chars() {
        if ch.is_ascii_digit() || (ch == '.' && !digits.is_empty() && !digits.contains('.')) {
            digits.push(ch);
        } else if !digits.is_empty() {
            break;
        }
    }
    digits.parse::<f64>().unwrap_or((fallback_idx + 1) as f64)
}

fn normalize_title_match(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric() || c.is_whitespace())
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

impl AnimeVostClient {
    pub fn new(http: reqwest::Client) -> Self {
        Self { http }
    }

    /// Looks up AnimeVost direct ad-free MP4 (720p/480p) voiceover for an anime title
    pub async fn find_translation(
        &self,
        title_ru: &str,
        title_en: Option<&str>,
    ) -> Option<TranslationOption> {
        let query = title_ru.trim();
        if query.is_empty() {
            return None;
        }

        let resp = self
            .http
            .post(format!("{ANIMEVOST_BASE}/search"))
            .form(&[("name", query)])
            .timeout(Duration::from_secs(4))
            .send()
            .await
            .ok()?;

        if !resp.status().is_success() {
            return None;
        }

        let parsed: VostSearchResp = resp.json().await.ok()?;
        let norm_ru = normalize_title_match(title_ru);
        let norm_en = title_en.map(normalize_title_match);

        // Pick best title match to avoid unrelated results
        let matched = parsed.data.into_iter().find(|item| {
            let t = normalize_title_match(&item.title);
            (!norm_ru.is_empty() && t.contains(&norm_ru))
                || norm_en
                    .as_ref()
                    .map(|en| !en.is_empty() && t.contains(en))
                    .unwrap_or(false)
        })?;

        let pl_resp = self
            .http
            .post(format!("{ANIMEVOST_BASE}/playlist"))
            .form(&[("id", matched.id.to_string())])
            .timeout(Duration::from_secs(4))
            .send()
            .await
            .ok()?;

        if !pl_resp.status().is_success() {
            return None;
        }

        let raw_eps: Vec<VostPlaylistItem> = pl_resp.json().await.ok()?;
        if raw_eps.is_empty() {
            return None;
        }

        let mut episodes: Vec<EpisodeInfo> = raw_eps
            .into_iter()
            .enumerate()
            .filter(|(_, e)| e.hd.is_some() || e.std.is_some())
            .map(|(idx, e)| {
                let num = extract_episode_number(&e.name, idx);
                EpisodeInfo {
                    number: num,
                    title: if e.name.trim().is_empty() {
                        format!("Серия {num}")
                    } else {
                        e.name
                    },
                    preview: e.preview,
                    duration: None,
                    opening: None,
                    ending: None,
                    hls_480: None,
                    hls_720: None,
                    hls_1080: None,
                    hls_4k: None,
                    mp4_480: e.std,
                    mp4_720: e.hd,
                    embed_url: None,
                }
            })
            .collect();

        if episodes.is_empty() {
            return None;
        }

        episodes.sort_by(|a, b| {
            a.number
                .partial_cmp(&b.number)
                .unwrap_or(std::cmp::Ordering::Equal)
        });

        let has_hd = episodes.iter().any(|e| e.mp4_720.is_some());
        Some(TranslationOption {
            id: format!("animevost-{}", matched.id),
            provider: "animevost".to_string(),
            title: "AnimeVost • Прямой MP4".to_string(),
            kind: "voice".to_string(),
            quality: if has_hd {
                "720p MP4".to_string()
            } else {
                "480p MP4".to_string()
            },
            episodes_count: episodes.len() as i32,
            embed_url: None,
            episodes,
        })
    }
}
