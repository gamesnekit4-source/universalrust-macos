use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

/// Iconic scene milestones for Breaking Bad (Во все тяжкие — 62 episodes).
/// Watching all 62 episodes and reaching the finale unlocks the legendary frame!
const SCENES: &[(u16, u32, &str, &str, &str)] = &[
    (1, 210, "Первый заезд в пустыню", "Уолтер Уайт в пустыне Альбукерке начинает путь.", "🚐"),
    (1, 2700, "Химия перемен", "Учитель химии решается на рискованную сделку с Джесси.", "⚗️"),
    (6, 2280, "Это не мет", "Гейзенберг впервые заявляет о себе в логове Туко.", "💥"),
    (7, 1950, "Сделка на свалке", "Партнёры понимают, во что ввязались.", "🔥"),
    (9, 2400, "Схватка в пустыне", "Хэнк выходит на след Туко Саламанки.", "🏜️"),
    (15, 1650, "Лучше звоните Солу", "На сцене появляется адвокат Сол Гудман.", "⚖️"),
    (18, 2100, "4 дня в пустыне", "Выживание в сломанном фургоне благодаря науке.", "🔋"),
    (19, 1400, "Los Pollos Hermanos", "Первая встреча с Густаво Фрингом.", "🍗"),
    (20, 2500, "Небо над Альбукерке", "Трагический финал второго сезона.", "✈️"),
    (27, 2340, "Одна минута", "Хэнк получает предупреждение за 60 секунд до засады.", "⏱️"),
    (30, 1800, "Муха в лаборатории", "Целая серия поиска идеального порядка.", "🪰"),
    (32, 2450, "Полмеры", "Майк Эрмантраут даёт главный урок Уолтеру.", "🕶️"),
    (33, 2550, "Полная мера", "Решающий поворот финала третьего сезона.", "🎯"),
    (34, 2150, "Канцелярский нож", "Гус Фринг молча демонстрирует свою власть.", "🔪"),
    (39, 1920, "Я тот, кто стучит", "Легендарный монолог Уолтера Уайта.", "🚪"),
    (43, 2400, "Здоровье!", "Визит Гуса, Майка и Джесси в Мексику.", "🥃"),
    (44, 2520, "Подвал", "Уолтер в панике узнаёт судьбу своих сбережений.", "💸"),
    (46, 2380, "Без лица", "Финальный ход в противостоянии с Густаво Фрингом.", "🔔"),
    (47, 1500, "Магниты, наука!", "Дерзкая операция у полицейского хранилища улик.", "🧲"),
    (51, 2400, "Мёртвый груз", "Ограбление поезда в пустыне.", "🚂"),
    (53, 1200, "Назови моё имя", "«Say my name» — «You're goddamn right».", "🎩"),
    (54, 2580, "Листья травы", "Хэнк находит книгу с посвящением Г.Б.", "📖"),
    (55, 2500, "Осторожнее", "Разговор в гараже: «Tread lightly».", "🚗"),
    (60, 2200, "Озимандия", "Один из величайших эпизодов в истории телевидения.", "👑"),
    (62, 2900, "Felina · Легенда кино", "Просмотрены все 62 серии «Во все тяжкие». Получена легендарная рамка!", "💎"),
];

pub const TOTAL: usize = SCENES.len();

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct Journal {
    awards: BTreeMap<usize, String>,
    complete: BTreeSet<u16>,
    ranges: BTreeMap<u16, Vec<(u32, u32)>>,
    finale: bool,
}

#[derive(Deserialize)]
pub struct Segment {
    pub episode: u16,
    pub start: u32,
    pub end: u32,
    pub duration: u32,
}

impl Journal {
    pub fn items(&self) -> Vec<Value> {
        self.awards
            .iter()
            .filter_map(|(&i, date)| {
                let &(ep, at, title, description, icon) = SCENES.get(i)?;
                Some(json!({
                    "id": format!("bb-{i}"),
                    "episode": ep,
                    "seconds": at,
                    "title": title,
                    "description": description,
                    "icon": icon,
                    "category": "Во все тяжкие (Breaking Bad)",
                    "rarity": if i == TOTAL - 1 { "legendary" } else { "common" },
                    "unlocked": true,
                    "unlocked_at": date,
                    "progress": 1,
                    "target": 1
                }))
            })
            .collect()
    }

    pub fn count(&self) -> usize {
        self.complete.len()
    }

    pub fn record(&mut self, s: Segment) -> Vec<Value> {
        let ep = s.episode;
        let mut fresh = vec![];
        if !self.complete.contains(&ep) {
            let ranges = self.ranges.entry(ep).or_default();
            ranges.push((s.start, s.end));
            ranges.sort_unstable();
            let mut merged: Vec<(u32, u32)> = vec![];
            for &(a, b) in ranges.iter() {
                if let Some(last) = merged.last_mut() {
                    if a <= last.1 + 100 {
                        last.1 = last.1.max(b);
                        continue;
                    }
                }
                merged.push((a, b));
            }
            let watched: u32 = merged.iter().map(|(a, b)| b - a).sum();
            *ranges = merged;
            if watched * 100 >= s.duration * 85 {
                self.complete.insert(ep);
                self.ranges.remove(&ep);
            }
        }
        for (i, &(episode, at, ..)) in SCENES.iter().enumerate() {
            let hit = episode == ep && s.start <= at * 1000 && s.end >= at * 1000;
            let earned = if i == TOTAL - 1 {
                self.finale |= hit;
                self.finale && (1..=62).all(|n| self.complete.contains(&n))
            } else {
                hit
            };
            if earned && !self.awards.contains_key(&i) {
                self.awards.insert(i, chrono::Utc::now().to_rfc3339());
                fresh.push(format!("bb-{i}"));
            }
        }
        if fresh.is_empty() {
            return vec![];
        }
        self.items()
            .into_iter()
            .filter(|v| fresh.iter().any(|key| v["id"] == key.as_str()))
            .collect()
    }
}
