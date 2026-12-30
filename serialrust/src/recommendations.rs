use std::collections::{HashMap, HashSet};

use crate::db::LocalDb;
use crate::error::AppResult;
use crate::models::{AnimeCard, RecommendationItem};
use crate::providers::{CatalogFilter, ProviderHub};

pub async fn build_recommendations(
    db: &LocalDb,
    providers: &ProviderHub,
) -> AppResult<Vec<RecommendationItem>> {
    let settings = db.get_settings()?;
    let library = db.list_library()?;
    let history = db.list_history()?;

    let mut genre_weights: HashMap<String, f64> = HashMap::new();
    let mut exclude_ids: HashSet<String> = HashSet::new();

    for g in &settings.liked_genres {
        *genre_weights.entry(g.to_lowercase()).or_default() += 4.5;
    }
    for g in &settings.disliked_genres {
        *genre_weights.entry(g.to_lowercase()).or_default() -= 7.0;
    }

    for entry in &library {
        if matches!(entry.status.as_str(), "completed" | "dropped") {
            exclude_ids.insert(entry.anime_id.clone());
        }
        let status_weight = match entry.status.as_str() {
            "watching" => 2.5,
            "completed" => 2.0,
            "planned" => 1.2,
            "dropped" => -3.5,
            _ => 0.5,
        };
        let fav_bonus = if entry.is_favorite { 3.0 } else { 0.0 };
        let score_delta = entry
            .score
            .map(|s| (s as f64 - 5.5) * 1.1)
            .unwrap_or(0.0);
        let total_w = status_weight + fav_bonus + score_delta;

        for g in &entry.genres {
            *genre_weights.entry(g.to_lowercase()).or_default() += total_w;
        }
    }

    for h in &history {
        let boost = (h.watched_count.max(1) as f64 * 0.45).min(3.0);
        for g in &h.genres {
            *genre_weights.entry(g.to_lowercase()).or_default() += boost;
        }
    }

    // Pull from the full curated IMDb/Kinopoisk Prestige Series + Prestige Movies pool (~800+ iconic hits, ZERO no-names!)
    let (prestige_series, prestige_movies) = tokio::join!(
        providers.get_prestige_series(),
        providers.get_prestige_movies()
    );

    let mut seen = HashSet::new();
    let mut candidates: Vec<AnimeCard> = Vec::new();
    // Interleave iconic series & movies so recommendations cover both seamlessly
    let mut si = prestige_series.into_iter();
    let mut mi = prestige_movies.into_iter();
    loop {
        let s = si.next();
        let m = mi.next();
        if s.is_none() && m.is_none() {
            break;
        }
        for card in [s, m].into_iter().flatten() {
            if !exclude_ids.contains(&card.id) && seen.insert(card.id.clone()) {
                candidates.push(card);
            }
        }
    }

    if candidates.is_empty() {
        let top_filter = CatalogFilter {
            page: 1,
            limit: 30,
            sorting: Some("RATING_DESC".into()),
            ..Default::default()
        };
        if let Ok(p) = providers.catalog(&top_filter).await {
            for card in p.items {
                if !exclude_ids.contains(&card.id) && seen.insert(card.id.clone()) {
                    candidates.push(card);
                }
            }
        }
    }

    let has_profile = !genre_weights.is_empty();
    let disliked_set: HashSet<String> = settings
        .disliked_genres
        .iter()
        .map(|s| s.to_lowercase())
        .collect();

    let mut scored: Vec<(f64, RecommendationItem)> = candidates
        .into_iter()
        .map(|card| {
            let mut score = crate::providers::vokino::prestige_score(&card) * 0.55;
            let mut matched_genres: Vec<String> = Vec::new();
            let mut has_disliked = false;

            for g in &card.genres {
                let gl = g.to_lowercase();
                if disliked_set.contains(&gl) {
                    has_disliked = true;
                }
                if let Some(&w) = genre_weights.get(&gl) {
                    score += w * 4.2;
                    if w > 1.0 {
                        matched_genres.push(g.clone());
                    }
                }
            }

            if has_disliked {
                score -= 35.0;
            }

            let mut reasons = Vec::new();
            if !matched_genres.is_empty() {
                let shown: Vec<String> = matched_genres.into_iter().take(3).collect();
                reasons.push(format!("По вашим жанрам: {}", shown.join(", ")));
            }
            if let Some(r) = card.rating {
                if r >= 8.0 {
                    reasons.push(format!("Топ IMDb {r:.1}"));
                } else if r >= 7.5 {
                    reasons.push(format!("Рейтинг IMDb {r:.1}"));
                }
            }
            if let Some(kp) = card.kinopoisk_rating {
                if kp >= 8.0 && Some(kp) != card.rating {
                    reasons.push(format!("Кинопоиск {kp:.1}"));
                }
            }
            if reasons.is_empty() {
                reasons.push(if has_profile {
                    "Культовый выбор по вашему вкусу".to_string()
                } else {
                    "Признанный хит IMDb и Кинопоиска".to_string()
                });
            }

            let pct = if has_profile {
                (58.0 + (score * 0.42)).clamp(52.0, 99.0) as i32
            } else {
                (68.0 + card.rating.unwrap_or(7.8) * 3.1).clamp(72.0, 98.0) as i32
            };

            (
                score,
                RecommendationItem {
                    anime: card,
                    match_score: pct,
                    reasons,
                },
            )
        })
        .collect();

    scored.sort_by(|a, b| {
        b.0.partial_cmp(&a.0)
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    Ok(scored.into_iter().take(24).map(|(_, item)| item).collect())
}
