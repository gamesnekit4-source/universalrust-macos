use std::collections::{HashMap, HashSet};

use crate::db::LocalDb;
use crate::error::AppResult;
use crate::models::{AnimeCard, RecommendationItem};
use crate::providers::aniliberty::CatalogFilter;
use crate::providers::ProviderHub;

/// Computes personalized local recommendations without any cloud or user account.
/// Weights are derived from local ratings, library statuses, watch history,
/// and user's explicit liked/disliked genre preferences.
pub async fn build_recommendations(
    db: &LocalDb,
    providers: &ProviderHub,
) -> AppResult<Vec<RecommendationItem>> {
    let settings = db.get_settings()?;
    let library = db.list_library()?;
    let history = db.list_history()?;

    let mut genre_weights: HashMap<String, f64> = HashMap::new();
    let mut exclude_ids: HashSet<String> = HashSet::new();

    // 1. Explicit genre preferences from user tuning
    for g in &settings.liked_genres {
        *genre_weights.entry(g.to_lowercase()).or_default() += 4.5;
    }
    for g in &settings.disliked_genres {
        *genre_weights.entry(g.to_lowercase()).or_default() -= 7.0;
    }

    // 2. Local library statuses & personal scores (1-10)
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

    // 3. Watch history engagement
    for h in &history {
        let boost = (h.watched_count.max(1) as f64 * 0.45).min(3.0);
        for g in &h.genres {
            *genre_weights.entry(g.to_lowercase()).or_default() += boost;
        }
    }

    // Fetch candidate pools IN PARALLEL (top rated + fresh releases)
    let top_filter = CatalogFilter {
        page: 1,
        limit: 36,
        sorting: Some("RATING_DESC".into()),
        ..Default::default()
    };
    let fresh_filter = CatalogFilter {
        page: 1,
        limit: 36,
        sorting: Some("FRESH_AT_DESC".into()),
        ..Default::default()
    };
    let (top_res, fresh_res) = tokio::join!(
        providers.catalog(&top_filter),
        providers.catalog(&fresh_filter)
    );
    let top_rated = top_res.map(|p| p.items).unwrap_or_default();
    let fresh = fresh_res.map(|p| p.items).unwrap_or_default();

    // Deduplicate candidate pool
    let mut seen = HashSet::new();
    let mut candidates: Vec<AnimeCard> = Vec::new();
    for card in top_rated.into_iter().chain(fresh.into_iter()) {
        if !exclude_ids.contains(&card.id) && seen.insert(card.id.clone()) {
            candidates.push(card);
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
            let mut score = card.rating.unwrap_or(7.0) * 4.0;
            let mut matched_genres: Vec<String> = Vec::new();
            let mut has_disliked = false;

            for g in &card.genres {
                let gl = g.to_lowercase();
                if disliked_set.contains(&gl) {
                    has_disliked = true;
                }
                if let Some(&w) = genre_weights.get(&gl) {
                    score += w * 3.5;
                    if w > 1.0 {
                        matched_genres.push(g.clone());
                    }
                }
            }

            if card.is_ongoing {
                score += 2.5;
            }
            if has_disliked {
                score -= 25.0;
            }

            let mut reasons = Vec::new();
            if !matched_genres.is_empty() {
                let shown: Vec<String> = matched_genres.into_iter().take(3).collect();
                reasons.push(format!("По вашим жанрам: {}", shown.join(", ")));
            }
            if let Some(r) = card.rating {
                if r >= 8.3 {
                    reasons.push(format!("Высокий рейтинг {r:.2}"));
                }
            }
            if card.is_ongoing {
                reasons.push("Актуальный онгоинг".to_string());
            }
            if reasons.is_empty() {
                reasons.push(if has_profile {
                    "Открытие для расширения вкуса".to_string()
                } else {
                    "Популярный тайтл для старта".to_string()
                });
            }

            let pct = if has_profile {
                (55.0 + score * 0.65).clamp(40.0, 99.0) as i32
            } else {
                (65.0 + card.rating.unwrap_or(7.5) * 3.2).clamp(60.0, 97.0) as i32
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

    Ok(scored.into_iter().take(18).map(|(_, item)| item).collect())
}
