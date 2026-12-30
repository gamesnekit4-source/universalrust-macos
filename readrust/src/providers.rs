use std::collections::{HashMap, HashSet};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use chrono::{DateTime, Datelike, Local, Utc};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
const WIKI_UA: &str = "ReadRustApp/1.0 (https://readrust-web.vercel.app; contact@readrust.app)";
const VERCEL_FALLBACK: &str = "https://readrust-web.vercel.app";
const BOOKS_JSON: &str = include_str!("../assets/books.json");

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct CuratedBook {
    pub slug: String,
    pub title: String,
    pub title_en: String,
    pub author: String,
    pub year: i32,
    pub rating: f64,
    pub genres: Vec<String>,
    pub description: String,
    pub cover_ol: Option<String>,
    pub cover_url: Option<String>,
    pub ilibrary_id: Option<i64>,
    pub wikisource_page: Option<String>,
    pub fantlab_id: Option<i64>,
    pub pages_approx: Option<i32>,
    pub characters: Option<Vec<CuratedChar>>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct CuratedChar {
    pub name: String,
    pub role: String,
}

#[derive(Debug, Clone, Default)]
pub struct CatalogFilter {
    pub page: u32,
    pub limit: usize,
    pub genre_id: Option<u32>,
    pub kind: Option<String>,
    pub status: Option<String>,
    pub year: Option<i32>,
    pub season: Option<String>,
    pub sorting: Option<String>,
}

#[derive(Clone)]
pub struct ProviderHub {
    pub http: Client,
    cache: Arc<RwLock<HashMap<String, (Instant, Value)>>>,
    books: Arc<Vec<CuratedBook>>,
}

fn proxy_img(url: &str) -> String {
    let t = url.trim();
    if t.is_empty() || t.starts_with("/api/image") || t.starts_with("data:") || t.starts_with('/') {
        return t.to_string();
    }
    format!("/api/image?url={}", urlencoding_encode(t))
}

pub fn urlencoding_encode(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

fn norm(s: &str) -> String {
    s.to_lowercase()
        .replace('ё', "е")
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn strip_html(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut in_tag = false;
    for ch in raw.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out.replace("&nbsp;", " ")
        .replace("&#160;", " ")
        .replace("&#151;", "—")
        .replace("&#150;", "–")
        .replace("&mdash;", "—")
        .replace("&ndash;", "–")
        .replace("&laquo;", "«")
        .replace("&raquo;", "»")
        .replace("&hellip;", "…")
        .replace("&quot;", "\"")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .trim()
        .to_string()
}

fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Complete pure-Rust Windows-1251 -> UTF-8 decoder (zero external encoding crates!)
fn decode_win1251(bytes: &[u8]) -> String {
    const TABLE: [char; 128] = [
        '\u{0402}','\u{0403}','\u{201A}','\u{0453}','\u{201E}','\u{2026}','\u{2020}','\u{2021}',
        '\u{20AC}','\u{2030}','\u{0409}','\u{2039}','\u{040A}','\u{040C}','\u{040B}','\u{040F}',
        '\u{0452}','\u{2018}','\u{2019}','\u{201C}','\u{201D}','\u{2022}','\u{2013}','\u{2014}',
        ' ','\u{2122}','\u{0459}','\u{203A}','\u{045A}','\u{045C}','\u{045B}','\u{045F}',
        '\u{00A0}','\u{040E}','\u{045E}','\u{0408}','\u{00A4}','\u{0490}','\u{00A6}','\u{00A7}',
        '\u{0401}','\u{00A9}','\u{0404}','\u{00AB}','\u{00AC}','\u{00AD}','\u{00AE}','\u{0407}',
        '\u{00B0}','\u{00B1}','\u{0406}','\u{0456}','\u{0491}','\u{00B5}','\u{00B6}','\u{00B7}',
        '\u{0451}','\u{2116}','\u{0454}','\u{00BB}','\u{0458}','\u{0405}','\u{0455}','\u{0457}',
        'А','Б','В','Г','Д','Е','Ж','З','И','Й','К','Л','М','Н','О','П',
        'Р','С','Т','У','Ф','Х','Ц','Ч','Ш','Щ','Ъ','Ы','Ь','Э','Ю','Я',
        'а','б','в','г','д','е','ж','з','и','й','к','л','м','н','о','п',
        'р','с','т','у','ф','х','ц','ч','ш','щ','ъ','ы','ь','э','ю','я',
    ];
    let mut s = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        if b < 0x80 {
            s.push(b as char);
        } else {
            s.push(TABLE[(b - 0x80) as usize]);
        }
    }
    s
}

fn cdnlibs_genre(id: u32) -> Option<u32> {
    match id {
        1 => Some(34),
        2 => Some(64),
        3 => Some(55),
        4 => Some(43),
        5 => Some(56),
        6 => Some(47),
        7 => Some(40),
        8 => Some(57),
        9 => Some(63),
        10 => Some(62),
        11 => Some(79),
        12 => Some(35),
        13 => Some(51),
        14 => Some(45),
        15 => Some(54),
        16 => Some(43),
        _ => None,
    }
}

fn genre_keywords(id: u32) -> &'static [&'static str] {
    match id {
        1 => &["экшен", "боевик", "action"],
        2 => &["фэнтези", "fantasy", "магия"],
        3 => &["приключен", "adventure"],
        4 => &["драма", "трагед", "drama"],
        5 => &["романтик", "любов", "romance"],
        6 => &["комед", "юмор", "comedy"],
        7 => &["детектив", "расследован", "mystery"],
        8 => &["психолог", "триллер"],
        9 => &["фантастик", "sci-fi", "космос"],
        10 => &["ужас", "хоррор", "триллер"],
        11 => &["исекай", "перерожден", "попадан", "фэнтези"],
        12 => &["боевые искусства", "сянься", "культивац"],
        13 => &["мистик", "сверхъестеств", "демон"],
        14 => &["истор", "самура"],
        15 => &["повседневн", "школа"],
        16 => &["классик", "литератур"],
        _ => &[],
    }
}

fn matches_genre(card: &Value, gid: u32) -> bool {
    let kws = genre_keywords(gid);
    if kws.is_empty() {
        return true;
    }
    let mut hay = card["title"].as_str().unwrap_or("").to_lowercase();
    hay.push(' ');
    hay.push_str(&card["description"].as_str().unwrap_or("").to_lowercase());
    if let Some(arr) = card["genres"].as_array() {
        for g in arr {
            if let Some(s) = g.as_str() {
                hay.push(' ');
                hay.push_str(&s.to_lowercase());
            }
        }
    }
    kws.iter().any(|k| hay.contains(k))
}

fn dedupe_cards(items: Vec<Value>) -> Vec<Value> {
    let mut seen_id = HashSet::new();
    let mut seen_title = HashSet::new();
    let mut out = Vec::new();
    for item in items {
        let id = item["id"].as_str().unwrap_or("").to_string();
        let title = item["title"].as_str().unwrap_or("").to_string();
        if id.is_empty() || title.is_empty() {
            continue;
        }
        let tk = format!("{}::{}", norm(&title), item["reader_mode"].as_str().unwrap_or(""));
        if seen_id.insert(id) && seen_title.insert(tk) {
            out.push(item);
        }
    }
    out
}

fn sort_cards(mut items: Vec<Value>, sorting: Option<&str>) -> Vec<Value> {
    match sorting.unwrap_or("POPULAR_DESC") {
        "RATING_DESC" => {
            items.sort_by(|a, b| {
                let ra = a["rating"].as_f64().unwrap_or(0.0);
                let rb = b["rating"].as_f64().unwrap_or(0.0);
                rb.partial_cmp(&ra).unwrap_or(std::cmp::Ordering::Equal)
            });
        }
        "YEAR_DESC" => {
            items.sort_by(|a, b| {
                b["year"].as_i64().unwrap_or(0).cmp(&a["year"].as_i64().unwrap_or(0))
            });
        }
        "YEAR_ASC" => {
            items.sort_by(|a, b| {
                a["year"].as_i64().unwrap_or(9999).cmp(&b["year"].as_i64().unwrap_or(9999))
            });
        }
        "FRESH_AT_DESC" => {
            items.sort_by(|a, b| {
                let ta = a["airing_at"].as_i64().unwrap_or_else(|| a["year"].as_i64().unwrap_or(0));
                let tb = b["airing_at"].as_i64().unwrap_or_else(|| b["year"].as_i64().unwrap_or(0));
                tb.cmp(&ta)
            });
        }
        _ => {}
    }
    items
}

fn prose_mirror_to_html(node: &Value, att_map: &HashMap<String, String>) -> String {
    if let Some(s) = node.as_str() {
        return escape_html(s);
    }
    if let Some(arr) = node.as_array() {
        return arr.iter().map(|n| prose_mirror_to_html(n, att_map)).collect();
    }
    let Some(obj) = node.as_object() else {
        return String::new();
    };
    let ntype = obj.get("type").and_then(|v| v.as_str()).unwrap_or("");
    if ntype == "text" {
        let mut t = escape_html(obj.get("text").and_then(|v| v.as_str()).unwrap_or(""));
        if let Some(marks) = obj.get("marks").and_then(|v| v.as_array()) {
            for m in marks {
                match m["type"].as_str().unwrap_or("") {
                    "bold" | "strong" => t = format!("<strong>{t}</strong>"),
                    "italic" | "em" => t = format!("<em>{t}</em>"),
                    "underline" => t = format!("<u>{t}</u>"),
                    "strike" => t = format!("<s>{t}</s>"),
                    _ => {}
                }
            }
        }
        return t;
    }
    if ntype == "hardBreak" {
        return "<br/>".to_string();
    }
    if ntype == "horizontalRule" {
        return "<hr/>".to_string();
    }
    if ntype == "image" {
        if let Some(imgs) = obj.get("attrs").and_then(|a| a.get("images")).and_then(|v| v.as_array()) {
            let mut html = String::new();
            for im in imgs {
                let k = im["image"].as_str().or_else(|| im["id"].as_str()).unwrap_or("");
                let u = att_map.get(k).cloned().or_else(|| im["url"].as_str().map(String::from)).unwrap_or_default();
                if !u.is_empty() {
                    html.push_str(&format!("<figure class=\"rr-novel-img\"><img src=\"{}\" loading=\"lazy\" alt=\"Иллюстрация\"/></figure>", proxy_img(&u)));
                }
            }
            return html;
        }
        let src = obj.get("attrs").and_then(|a| a.get("src")).and_then(|v| v.as_str()).unwrap_or("");
        if !src.is_empty() {
            return format!("<figure class=\"rr-novel-img\"><img src=\"{}\" loading=\"lazy\" alt=\"Иллюстрация\"/></figure>", proxy_img(src));
        }
        return String::new();
    }
    let inner = obj.get("content").map(|c| prose_mirror_to_html(c, att_map)).unwrap_or_default();
    match ntype {
        "doc" => inner,
        "paragraph" => if inner.trim().is_empty() { String::new() } else { format!("<p>{inner}</p>") },
        "heading" => format!("<h2>{inner}</h2>"),
        "blockquote" => format!("<blockquote>{inner}</blockquote>"),
        "bulletList" => format!("<ul>{inner}</ul>"),
        "orderedList" => format!("<ol>{inner}</ol>"),
        "listItem" => format!("<li>{inner}</li>"),
        _ => inner,
    }
}

impl ProviderHub {
    pub fn new() -> Result<Self, reqwest::Error> {
        #[cfg(target_os = "macos")]
        let http = Client::builder()
            .no_proxy()
            .user_agent(UA)
            .connect_timeout(Duration::from_secs(3))
            .timeout(Duration::from_secs(9))
            .pool_max_idle_per_host(3)
            .pool_idle_timeout(Duration::from_secs(15))
            .build()?;
        #[cfg(not(target_os = "macos"))]
        let http = Client::builder()
            .no_proxy()
            .user_agent(UA)
            .connect_timeout(Duration::from_secs(3))
            .timeout(Duration::from_secs(9))
            .pool_max_idle_per_host(24)
            .build()?;
        let books: Vec<CuratedBook> = serde_json::from_str(BOOKS_JSON).unwrap_or_default();
        Ok(Self {
            http,
            cache: Arc::new(RwLock::new(HashMap::new())),
            books: Arc::new(books),
        })
    }

    pub fn clear_cache(&self) -> usize {
        if let Ok(mut g) = self.cache.write() {
            let n = g.len();
            g.clear();
            g.shrink_to_fit();
            return n;
        }
        0
    }

    fn cache_get(&self, key: &str) -> Option<Value> {
        let g = self.cache.read().ok()?;
        let (exp, val) = g.get(key)?;
        if *exp > Instant::now() {
            Some(val.clone())
        } else {
            None
        }
    }

    fn cache_set(&self, key: String, val: Value, ttl_secs: u64) {
        if let Ok(mut g) = self.cache.write() {
            #[cfg(target_os = "macos")]
            const MAX_CACHE: usize = 60;
            #[cfg(not(target_os = "macos"))]
            const MAX_CACHE: usize = 600;
            if g.len() >= MAX_CACHE {
                let now = Instant::now();
                g.retain(|_, (exp, _)| *exp > now);
                #[cfg(target_os = "macos")]
                if g.len() >= MAX_CACHE {
                    g.clear();
                    g.shrink_to(64);
                }
            }
            g.insert(key, (Instant::now() + Duration::from_secs(ttl_secs), val));
        }
    }

    pub fn genres(&self) -> Value {
        json!([
            {"id":1,"name":"Экшен"},{"id":2,"name":"Фэнтези"},{"id":3,"name":"Приключения"},
            {"id":4,"name":"Драма"},{"id":5,"name":"Романтика"},{"id":6,"name":"Комедия"},
            {"id":7,"name":"Детектив"},{"id":8,"name":"Психология"},{"id":9,"name":"Фантастика"},
            {"id":10,"name":"Ужасы"},{"id":11,"name":"Исекай"},{"id":12,"name":"Боевые искусства"},
            {"id":13,"name":"Мистика"},{"id":14,"name":"Исторический"},{"id":15,"name":"Повседневность"},
            {"id":16,"name":"Классика"}
        ])
    }

    // --- Books ---

    fn book_to_card(&self, b: &CuratedBook) -> Value {
        let poster = if let Some(u) = &b.cover_url {
            proxy_img(u)
        } else if let Some(ol) = &b.cover_ol {
            proxy_img(&format!("https://covers.openlibrary.org/b/olid/{ol}-L.jpg"))
        } else {
            String::new()
        };
        let has_online = b.ilibrary_id.is_some() || b.wikisource_page.is_some();
        let chs = b.pages_approx.map(|p| (p / 18).max(8)).unwrap_or(20);
        json!({
            "id": format!("bk:{}", b.slug),
            "aniliberty_id": null,
            "shikimori_id": null,
            "mal_id": null,
            "title": b.title,
            "title_en": format!("{} · {}", b.author, b.title_en),
            "poster": poster,
            "year": b.year,
            "kind": "Книга",
            "status": if has_online { "Полный текст онлайн" } else { "Завершена" },
            "is_ongoing": false,
            "rating": b.rating,
            "shikimori_rating": b.rating,
            "episodes_total": chs,
            "episodes_aired": chs,
            "age_rating": "12+",
            "genres": b.genres,
            "authors": [b.author],
            "description": b.description,
            "publish_day": null,
            "publish_day_num": null,
            "source": "books",
            "airing_at": null,
            "next_episode": null,
            "reader_mode": "text"
        })
    }

    pub fn get_prestige_books(&self) -> Vec<Value> {
        self.books.iter().map(|b| self.book_to_card(b)).collect()
    }

    // --- MangaLib (site_id=1) & RanobeLib (site_id=3) ---

    fn cdnlibs_to_card(&self, site_id: u8, item: &Value) -> Value {
        let prefix = if site_id == 3 { "rl" } else { "ml" };
        let slug = item["slug_url"].as_str().unwrap_or("");
        let cover_raw = item["cover"]["default"]
            .as_str()
            .or_else(|| item["cover"]["md"].as_str())
            .or_else(|| item["cover"]["thumbnail"].as_str())
            .unwrap_or("");
        let title = item["rus_name"]
            .as_str()
            .filter(|s| !s.is_empty())
            .or_else(|| item["name"].as_str())
            .unwrap_or("Без названия");
        let title_en = item["eng_name"].as_str().or_else(|| {
            let n = item["name"].as_str().unwrap_or("");
            if !n.is_empty() && n != title { Some(n) } else { None }
        });
        let tid = item["type"]["id"].as_u64().unwrap_or(0);
        let kind = if site_id == 3 {
            if tid == 10 { "Ранобэ" } else { "Веб-новелла" }
        } else {
            match tid {
                5 => "Манхва",
                6 => "Маньхуа",
                9 => "Комикс",
                _ => "Манга",
            }
        };
        let status_label = item["status"]["label"].as_str().unwrap_or("Выходит");
        let is_ongoing = item["status"]["id"].as_u64() == Some(1)
            || status_label.to_lowercase().contains("онгоинг")
            || status_label.to_lowercase().contains("выход");
        let rating = item["rating"]["averageFormated"]
            .as_str()
            .and_then(|s| s.replace(',', ".").parse::<f64>().ok())
            .or_else(|| item["rating"]["average"].as_str().and_then(|s| s.parse::<f64>().ok()))
            .or_else(|| item["rating"]["average"].as_f64())
            .filter(|r| *r > 0.0)
            .map(|r| (r * 10.0).round() / 10.0);
        let year = item["releaseDate"]
            .as_str()
            .or_else(|| item["releaseDateString"].as_str())
            .and_then(|s| s.get(0..4))
            .and_then(|s| s.parse::<i32>().ok())
            .or_else(|| item["releaseDate"].as_i64().map(|y| y as i32));
        let genres: Vec<String> = item["genres"]
            .as_array()
            .map(|a| a.iter().filter_map(|g| g["name"].as_str().map(String::from)).collect())
            .unwrap_or_default();
        let authors: Vec<String> = item["authors"]
            .as_array()
            .map(|a| a.iter().filter_map(|x| x["name"].as_str().map(String::from)).collect())
            .unwrap_or_default();
        let uploaded = item["items_count"]["uploaded"].as_i64();
        let total = item["items_count"]["total"].as_i64().or(uploaded);
        let desc = item["summary"].as_str().map(strip_html).filter(|s| !s.is_empty());

        json!({
            "id": format!("{prefix}:{slug}"),
            "aniliberty_id": null,
            "shikimori_id": null,
            "mal_id": null,
            "title": title,
            "title_en": title_en,
            "poster": proxy_img(cover_raw),
            "year": year,
            "kind": kind,
            "status": status_label,
            "is_ongoing": is_ongoing,
            "rating": rating,
            "shikimori_rating": rating,
            "episodes_total": total,
            "episodes_aired": uploaded,
            "age_rating": item["ageRestriction"]["label"].as_str(),
            "genres": if genres.is_empty() { vec![kind.to_string()] } else { genres },
            "authors": authors,
            "description": desc,
            "publish_day": null,
            "publish_day_num": null,
            "source": if site_id == 3 { "ranobelib" } else { "mangalib" },
            "airing_at": null,
            "next_episode": null,
            "reader_mode": if site_id == 3 { "text" } else { "images" }
        })
    }

    pub async fn cdnlibs_catalog(
        &self,
        site_id: u8,
        page: u32,
        types: &[u32],
        genre_id: Option<u32>,
        status_id: Option<u32>,
        sort_by: Option<&str>,
        sort_type: Option<&str>,
        q: Option<&str>,
    ) -> Vec<Value> {
        let mut qs = format!("site_id[]={site_id}&page={page}");
        for t in types {
            qs.push_str(&format!("&types[]={t}"));
        }
        if let Some(g) = genre_id.and_then(cdnlibs_genre) {
            qs.push_str(&format!("&genres[]={g}"));
        }
        if let Some(st) = status_id {
            qs.push_str(&format!("&status[]={st}"));
        }
        if let Some(sb) = sort_by {
            qs.push_str(&format!("&sort_by={sb}&sort_type={}", sort_type.unwrap_or("desc")));
        }
        if let Some(query) = q.filter(|s| !s.trim().is_empty()) {
            qs.push_str(&format!("&q={}", urlencoding_encode(query.trim())));
        }
        let ck = format!("cdn:cat:{qs}");
        if let Some(v) = self.cache_get(&ck) {
            return v.as_array().cloned().unwrap_or_default();
        }
        let referer = if site_id == 3 { "https://ranobelib.me/" } else { "https://mangalib.me/" };
        let url = format!("https://api.lib.social/api/manga?{qs}");
        let res = self.http.get(&url)
            .header("Accept", "application/json")
            .header("Site-Id", site_id.to_string())
            .header("Referer", referer)
            .timeout(Duration::from_secs(9))
            .send()
            .await;
        let Ok(resp) = res else { return vec![]; };
        if !resp.status().is_success() {
            return vec![];
        }
        let Ok(body) = resp.json::<Value>().await else { return vec![]; };
        let items: Vec<Value> = body["data"]
            .as_array()
            .map(|a| a.iter().map(|x| self.cdnlibs_to_card(site_id, x)).collect())
            .unwrap_or_default();
        if !items.is_empty() {
            self.cache_set(ck, Value::Array(items.clone()), 600);
        }
        items
    }

    async fn cdnlibs_detail(&self, site_id: u8, slug: &str) -> Option<Value> {
        let ck = format!("cdn:det:{site_id}:{slug}");
        if let Some(v) = self.cache_get(&ck) {
            return Some(v);
        }
        let referer = if site_id == 3 { "https://ranobelib.me/" } else { "https://mangalib.me/" };
        let url = format!(
            "https://api.lib.social/api/manga/{}?fields[]=background&fields[]=eng_name&fields[]=summary&fields[]=releaseDate&fields[]=genres&fields[]=tags&fields[]=authors&fields[]=artists&fields[]=rate_avg&fields[]=status_id",
            urlencoding_encode(slug)
        );
        let mut resp = self.http.get(&url)
            .header("Accept", "application/json")
            .header("Site-Id", site_id.to_string())
            .header("Referer", referer)
            .send()
            .await
            .ok()?;
        if !resp.status().is_success() {
            let plain = format!("https://api.lib.social/api/manga/{}", urlencoding_encode(slug));
            resp = self.http.get(&plain)
                .header("Accept", "application/json")
                .header("Site-Id", site_id.to_string())
                .header("Referer", referer)
                .send()
                .await
                .ok()?;
            if !resp.status().is_success() {
                return None;
            }
        }
        let json = resp.json::<Value>().await.ok()?;
        let data = json.get("data")?.clone();
        self.cache_set(ck, data.clone(), 1800);
        Some(data)
    }

    async fn cdnlibs_chapters(&self, site_id: u8, slug: &str) -> (Vec<Value>, Vec<String>) {
        let ck = format!("cdn:chs:{site_id}:{slug}");
        if let Some(v) = self.cache_get(&ck) {
            let eps = v["episodes"].as_array().cloned().unwrap_or_default();
            let teams = v["teams"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
            return (eps, teams);
        }
        let referer = if site_id == 3 { "https://ranobelib.me/" } else { "https://mangalib.me/" };
        let url = format!("https://api.lib.social/api/manga/{}/chapters", urlencoding_encode(slug));
        let Ok(resp) = self.http.get(&url)
            .header("Accept", "application/json")
            .header("Site-Id", site_id.to_string())
            .header("Referer", referer)
            .send()
            .await else { return (vec![], vec![]); };
        if !resp.status().is_success() {
            return (vec![], vec![]);
        }
        let Ok(json) = resp.json::<Value>().await else { return (vec![], vec![]); };
        let mut team_set = HashSet::new();
        let mut eps = Vec::new();
        for (idx, ch) in json["data"].as_array().into_iter().flatten().enumerate() {
            let b = ch["branches"].as_array().and_then(|a| a.first());
            if let Some(teams) = b.and_then(|x| x["teams"].as_array()) {
                for t in teams {
                    if let Some(name) = t["name"].as_str() {
                        team_set.insert(name.to_string());
                    }
                }
            }
            let vol = ch["volume"].as_str().unwrap_or("1");
            let num = ch["number"].as_str().unwrap_or("");
            let name = ch["name"].as_str().unwrap_or("").trim();
            let base = format!("Том {vol} · Глава {num}");
            let full = if name.is_empty() { base } else { format!("{base} — {name}") };
            let bid = b.and_then(|x| x["branch_id"].as_i64()).map(|n| n.to_string());
            eps.push(json!({
                "number": idx + 1,
                "title": full,
                "preview": null, "duration": null, "opening": null, "ending": null,
                "hls_480": null, "hls_720": null, "hls_1080": null, "hls_4k": null,
                "mp4_480": null, "mp4_720": null, "embed_url": null,
                "chapter_id": ch["id"].as_i64().map(|n| n.to_string()),
                "volume": vol,
                "chapter_num": num,
                "source": if site_id == 3 { "ranobelib" } else { "mangalib" },
                "slug": slug,
                "branch_id": bid,
                "upload_date": b.and_then(|x| x["created_at"].as_str()),
                "reader_mode": if site_id == 3 { "text" } else { "images" }
            }));
        }
        let teams: Vec<String> = team_set.into_iter().take(8).collect();
        if !eps.is_empty() {
            self.cache_set(ck, json!({"episodes": eps, "teams": teams}), 900);
        }
        (eps, teams)
    }

    async fn ranobelib_chapter_content(&self, slug: &str, vol: &str, num: &str, branch: Option<&str>) -> Option<Value> {
        let mut qs = format!("number={}&volume={}", urlencoding_encode(num), urlencoding_encode(vol));
        if let Some(b) = branch.filter(|s| !s.is_empty()) {
            qs.push_str(&format!("&branch_id={}", urlencoding_encode(b)));
        }
        let ck = format!("rl:ch:{slug}:{qs}");
        if let Some(v) = self.cache_get(&ck) {
            return Some(v);
        }
        let url = format!("https://api.lib.social/api/manga/{}/chapter?{qs}", urlencoding_encode(slug));
        let resp = self.http.get(&url)
            .header("Accept", "application/json")
            .header("Site-Id", "3")
            .header("Referer", "https://ranobelib.me/")
            .send()
            .await
            .ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let json = resp.json::<Value>().await.ok()?;
        let d = json.get("data")?;
        let mut att_map = HashMap::new();
        let mut images = Vec::new();
        if let Some(atts) = d["attachments"].as_array() {
            for att in atts {
                if let Some(u) = att["url"].as_str() {
                    let full = if u.starts_with("http") { u.to_string() } else { format!("https://ranobelib.me{u}") };
                    if let Some(n) = att["name"].as_str() { att_map.insert(n.to_string(), full.clone()); }
                    if let Some(f) = att["filename"].as_str() { att_map.insert(f.to_string(), full.clone()); }
                    if let Some(id) = att["id"].as_i64() { att_map.insert(id.to_string(), full.clone()); }
                    images.push(proxy_img(&full));
                }
            }
        }
        let html = if let Some(s) = d["content"].as_str() {
            s.to_string()
        } else if d["content"].is_object() {
            prose_mirror_to_html(&d["content"], &att_map)
        } else {
            "<p>Текст главы временно недоступен.</p>".to_string()
        };
        let label = format!("Том {} · Глава {}", d["volume"].as_str().unwrap_or(vol), d["number"].as_str().unwrap_or(num));
        let name = d["name"].as_str().unwrap_or("").trim();
        let title = if name.is_empty() { label.clone() } else { format!("{label} — {name}") };
        let out = json!({
            "kind": "text",
            "title": title,
            "chapter_label": label,
            "source": "RanobeLib",
            "html": html,
            "images": images
        });
        self.cache_set(ck, out.clone(), 3600);
        Some(out)
    }

    // --- ReManga (Russian Manga/Manhwa/Manhua Pages + Latest Chapters!) ---

    fn remanga_to_card(&self, item: &Value) -> Value {
        let cover_path = item["cover"]["high"]
            .as_str()
            .or_else(|| item["cover"]["mid"].as_str())
            .or_else(|| item["img"]["high"].as_str())
            .or_else(|| item["img"]["mid"].as_str())
            .unwrap_or("");
        let full_cover = if cover_path.is_empty() {
            String::new()
        } else if cover_path.starts_with("http") {
            cover_path.to_string()
        } else if cover_path.starts_with('/') {
            format!("https://remanga.org{cover_path}")
        } else {
            format!("https://remanga.org/media/{cover_path}")
        };
        let tname = item["type"]["name"].as_str().unwrap_or("").to_lowercase();
        let kind = if tname.contains("манхв") { "Манхва" } else if tname.contains("маньх") { "Маньхуа" } else if tname.contains("комикс") { "Комикс" } else { "Манга" };
        let rating = item["avg_rating"].as_str().and_then(|s| s.parse::<f64>().ok()).or_else(|| item["avg_rating"].as_f64()).map(|r| (r * 10.0).round() / 10.0);
        let status = item["status"]["name"].as_str().unwrap_or("Продолжается");
        let is_ongoing = status.to_lowercase().contains("продолж") || status.to_lowercase().contains("выход");
        let genres: Vec<String> = item["genres"].as_array().map(|a| a.iter().filter_map(|g| g["name"].as_str().map(String::from)).collect()).unwrap_or_default();

        json!({
            "id": format!("rm:{}", item["dir"].as_str().unwrap_or("")),
            "aniliberty_id": null, "shikimori_id": null, "mal_id": null,
            "title": item["main_name"].as_str().or_else(|| item["rus_name"].as_str()).unwrap_or("Без названия"),
            "title_en": item["secondary_name"].as_str().or_else(|| item["en_name"].as_str()),
            "poster": proxy_img(&full_cover),
            "year": item["issue_year"].as_i64(),
            "kind": kind,
            "status": status,
            "is_ongoing": is_ongoing,
            "rating": rating,
            "shikimori_rating": rating,
            "episodes_total": item["count_chapters"].as_i64(),
            "episodes_aired": item["count_chapters"].as_i64(),
            "age_rating": item["age_limit"].as_i64().map(|n| format!("{n}+")),
            "genres": if genres.is_empty() { vec![kind.to_string()] } else { genres },
            "description": item["description"].as_str().map(strip_html),
            "publish_day": null, "publish_day_num": null,
            "source": "remanga", "airing_at": null, "next_episode": null,
            "reader_mode": "images"
        })
    }

    async fn remanga_search_raw(&self, q: &str, count: usize) -> Vec<Value> {
        let qt = q.trim();
        if qt.is_empty() {
            return vec![];
        }
        let ck = format!("rm:s:{}:{count}", qt.to_lowercase());
        if let Some(v) = self.cache_get(&ck) {
            return v.as_array().cloned().unwrap_or_default();
        }
        let url = format!("https://api.remanga.org/api/v2/search/?query={}&count={count}", urlencoding_encode(qt));
        let Ok(resp) = self.http.get(&url).header("Accept", "application/json").header("Referer", "https://remanga.org/").send().await else { return vec![]; };
        if !resp.status().is_success() {
            return vec![];
        }
        let Ok(json) = resp.json::<Value>().await else { return vec![]; };
        let mut results = json["results"].as_array().cloned().unwrap_or_default();
        let nq = norm(qt);
        results.sort_by(|a, b| {
            let score = |x: &Value| -> i64 {
                let n1 = norm(x["main_name"].as_str().unwrap_or(""));
                let n2 = norm(x["secondary_name"].as_str().unwrap_or(""));
                let mut pts = 0i64;
                if n1 == nq || n2 == nq { pts += 1000; }
                else if n1.starts_with(&nq) || n2.starts_with(&nq) { pts += 400; }
                else if n1.contains(&nq) || n2.contains(&nq) { pts += 150; }
                pts += x["count_chapters"].as_i64().unwrap_or(0).min(300);
                pts
            };
            score(b).cmp(&score(a))
        });
        if !results.is_empty() {
            self.cache_set(ck, Value::Array(results.clone()), 600);
        }
        results
    }

    async fn remanga_title(&self, dir: &str) -> Option<Value> {
        let ck = format!("rm:t:{dir}");
        if let Some(v) = self.cache_get(&ck) {
            return Some(v);
        }
        let url = format!("https://api.remanga.org/api/v2/titles/{}/", urlencoding_encode(dir));
        let resp = self.http.get(&url).header("Accept", "application/json").header("Referer", "https://remanga.org/").send().await.ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let json = resp.json::<Value>().await.ok()?;
        self.cache_set(ck, json.clone(), 1800);
        Some(json)
    }

    async fn remanga_translations_for_dir(&self, dir: &str) -> Vec<Value> {
        let Some(detail) = self.remanga_title(dir).await else { return vec![]; };
        let Some(branches) = detail["branches"].as_array() else { return vec![]; };
        let mut out = Vec::new();
        for br in branches.iter().take(2) {
            let Some(bid) = br["id"].as_i64() else { continue; };
            let url = format!("https://api.remanga.org/api/v2/titles/chapters/?branch_id={bid}&ordering=index&count=150&page=1");
            let Ok(resp) = self.http.get(&url).header("Accept", "application/json").header("Referer", "https://remanga.org/").send().await else { continue; };
            let Ok(json) = resp.json::<Value>().await else { continue; };
            let rows = json["results"].as_array().cloned().unwrap_or_default();
            if rows.is_empty() {
                continue;
            }
            let mut free_count = 0usize;
            let episodes: Vec<Value> = rows.iter().enumerate().map(|(idx, ch)| {
                let paid = ch["is_paid"].as_bool().unwrap_or(false);
                if !paid { free_count += 1; }
                let tome = ch["tome"].as_i64().unwrap_or(1);
                let num = ch["chapter"].as_str().map(String::from).unwrap_or_else(|| (idx + 1).to_string());
                let name = ch["name"].as_str().unwrap_or("").trim();
                let base = format!("Том {tome} · Глава {num}");
                let mut title = if name.is_empty() { base } else { format!("{base} — {name}") };
                if paid { title.push_str(" 🔒"); }
                json!({
                    "number": idx + 1, "title": title,
                    "preview": null, "duration": null, "opening": null, "ending": null,
                    "hls_480": null, "hls_720": null, "hls_1080": null, "hls_4k": null,
                    "mp4_480": null, "mp4_720": null, "embed_url": null,
                    "chapter_id": ch["id"].as_i64().map(|n| n.to_string()),
                    "volume": tome.to_string(),
                    "chapter_num": num,
                    "source": "remanga",
                    "branch_id": bid.to_string(),
                    "upload_date": ch["upload_date"].as_str(),
                    "reader_mode": "images",
                    "is_paid": paid
                })
            }).collect();
            let team = br["publishers"].as_array()
                .and_then(|a| a.first())
                .and_then(|p| p["name"].as_str())
                .unwrap_or("ReManga RU");
            out.push(json!({
                "id": format!("remanga:{bid}"),
                "provider": "ReManga",
                "title": format!("ReManga · {team}"),
                "kind": "images",
                "quality": if free_count > 0 { format!("{free_count} беспл. глав") } else { "HD сканы".to_string() },
                "episodes_count": episodes.len(),
                "embed_url": null,
                "episodes": episodes
            }));
        }
        out
    }

    async fn remanga_chapter_pages(&self, chapter_id: &str) -> Option<Value> {
        let ck = format!("rm:p:{chapter_id}");
        if let Some(v) = self.cache_get(&ck) {
            return Some(v);
        }
        let url = format!("https://api.remanga.org/api/v2/titles/chapters/{}/", urlencoding_encode(chapter_id));
        let resp = self.http.get(&url).header("Accept", "application/json").header("Referer", "https://remanga.org/").send().await.ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let json = resp.json::<Value>().await.ok()?;
        let mut pages = Vec::new();
        if let Some(arr) = json["pages"].as_array() {
            for item in arr {
                if let Some(sub) = item.as_array() {
                    for p in sub {
                        if let Some(link) = p["link"].as_str() {
                            pages.push(proxy_img(link));
                        }
                    }
                } else if let Some(link) = item["link"].as_str() {
                    pages.push(proxy_img(link));
                }
            }
        }
        let label = format!("Том {} · Глава {}", json["tome"].as_i64().unwrap_or(1), json["chapter"].as_str().unwrap_or(""));
        let name = json["name"].as_str().unwrap_or("").trim();
        let title = if name.is_empty() { label.clone() } else { format!("{label} — {name}") };
        let out = json!({
            "kind": "images",
            "title": title,
            "chapter_label": label,
            "source": "ReManga",
            "pages": pages,
            "note": if pages.is_empty() && json["is_paid"].as_bool().unwrap_or(false) {
                Some("Эта глава платная на ReManga — выберите другую ветку перевода или источник MangaDex.")
            } else { None }
        });
        self.cache_set(ck, out.clone(), 3600);
        Some(out)
    }

    // --- iLibrary.ru + Wikisource RU + FantLab ---

    async fn ilibrary_chapters(&self, book_id: i64) -> Vec<Value> {
        let ck = format!("ilib:chs:{book_id}");
        if let Some(v) = self.cache_get(&ck) {
            return v.as_array().cloned().unwrap_or_default();
        }
        let url = format!("https://ilibrary.ru/text/{book_id}/index.html");
        let Ok(resp) = self.http.get(&url).send().await else { return vec![]; };
        let Ok(bytes) = resp.bytes().await else { return vec![]; };
        let html = decode_win1251(&bytes);
        let needle = format!("href=\"/text/{book_id}/p.");
        let mut parts: Vec<(u32, String, String)> = Vec::new();
        let mut seen = HashSet::new();
        let mut rest = html.as_str();
        while let Some(pos) = rest.find(&needle) {
            rest = &rest[pos + needle.len()..];
            let Some(slash) = rest.find('/') else { break; };
            let num_str = &rest[..slash];
            if let Ok(pnum) = num_str.parse::<u32>() {
                if let Some(gt) = rest.find('>') {
                    let after = &rest[gt + 1..];
                    if let Some(lt) = after.find('<') {
                        let lbl = strip_html(&after[..lt]);
                        if !lbl.is_empty() && !lbl.to_lowercase().contains("читать онлайн") && seen.insert(pnum) {
                            parts.push((pnum, format!("p.{pnum}"), lbl));
                        }
                    }
                }
            }
        }
        parts.sort_by_key(|x| x.0);
        if parts.is_empty() {
            parts.push((1, "p.1".to_string(), "Глава 1".to_string()));
        }
        let eps: Vec<Value> = parts.into_iter().take(180).enumerate().map(|(idx, (_, part, lbl))| {
            json!({
                "number": idx + 1,
                "title": format!("Глава {} · {lbl}", idx + 1),
                "preview": null, "duration": null, "opening": null, "ending": null,
                "hls_480": null, "hls_720": null, "hls_1080": null, "hls_4k": null,
                "mp4_480": null, "mp4_720": null, "embed_url": null,
                "chapter_id": format!("{book_id}:{part}"),
                "volume": "1",
                "chapter_num": (idx + 1).to_string(),
                "source": "ilibrary",
                "reader_mode": "text"
            })
        }).collect();
        self.cache_set(ck, Value::Array(eps.clone()), 3600 * 6);
        eps
    }

    async fn ilibrary_chapter_content(&self, book_id: i64, part: &str) -> Option<Value> {
        let ck = format!("ilib:txt:{book_id}:{part}");
        if let Some(v) = self.cache_get(&ck) {
            return Some(v);
        }
        let url = format!("https://ilibrary.ru/text/{book_id}/{part}/index.html");
        let resp = self.http.get(&url).send().await.ok()?;
        let bytes = resp.bytes().await.ok()?;
        let html = decode_win1251(&bytes);
        let title = html.find("<title>").or_else(|| html.find("<TITLE>"))
            .and_then(|s| {
                let sub = &html[s + 7..];
                sub.find("</").map(|e| strip_html(&sub[..e]))
            })
            .unwrap_or_else(|| format!("Глава {part}"));

        let start = html.find("id=\"text\"").unwrap_or(0);
        let chunk = &html[start..];
        let end = chunk.find("id=\"bnav\"").unwrap_or(chunk.len());
        let core = &chunk[..end];

        let mut paras = Vec::new();
        for tag in ["<z>", "<p>", "<h2>", "<h3>"] {
            let close = format!("</{}", &tag[1..]);
            let mut cursor = core;
            while let Some(a) = cursor.find(tag) {
                cursor = &cursor[a + tag.len()..];
                if let Some(b) = cursor.find(&close) {
                    let clean = strip_html(&cursor[..b]);
                    if clean.len() > 2 {
                        paras.push(clean);
                    }
                    cursor = &cursor[b + close.len()..];
                } else {
                    break;
                }
            }
            if !paras.is_empty() && tag == "<z>" {
                break;
            }
        }
        if paras.is_empty() {
            return None;
        }
        let safe_html = paras.iter().map(|p| format!("<p>{}</p>", escape_html(p))).collect::<Vec<_>>().join("\n");
        let out = json!({
            "kind": "text",
            "title": title,
            "chapter_label": title,
            "source": "iLibrary.ru (Классика)",
            "html": safe_html,
            "paragraphs": paras
        });
        self.cache_set(ck, out.clone(), 3600 * 12);
        Some(out)
    }

    async fn wikisource_chapters(&self, page: &str) -> Vec<Value> {
        let ck = format!("ws:chs:{page}");
        if let Some(v) = self.cache_get(&ck) {
            return v.as_array().cloned().unwrap_or_default();
        }
        let url = format!(
            "https://ru.wikisource.org/w/api.php?action=parse&page={}&prop=links&format=json",
            urlencoding_encode(page)
        );
        let Ok(resp) = self.http.get(&url).header("User-Agent", WIKI_UA).send().await else { return vec![]; };
        let Ok(json) = resp.json::<Value>().await else { return vec![]; };
        let prefix = format!("{page}/");
        let mut subpages: Vec<String> = json["parse"]["links"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|l| l.get("exists").is_some())
            .filter_map(|l| l["*"].as_str().map(String::from))
            .filter(|s| s.starts_with(&prefix) && !s.ends_with("/ДО") && !s.contains("Примечан"))
            .take(150)
            .collect();
        if subpages.is_empty() {
            subpages.push(page.to_string());
        }
        let eps: Vec<Value> = subpages.into_iter().enumerate().map(|(idx, p)| {
            let short = p.strip_prefix(&prefix).unwrap_or("Полный текст").replace('/', " · ");
            json!({
                "number": idx + 1, "title": short,
                "preview": null, "duration": null, "opening": null, "ending": null,
                "hls_480": null, "hls_720": null, "hls_1080": null, "hls_4k": null,
                "mp4_480": null, "mp4_720": null, "embed_url": null,
                "chapter_id": p, "volume": "1", "chapter_num": (idx + 1).to_string(),
                "source": "wikisource", "reader_mode": "text"
            })
        }).collect();
        self.cache_set(ck, Value::Array(eps.clone()), 3600 * 6);
        eps
    }

    async fn wikisource_content(&self, page: &str) -> Option<Value> {
        let ck = format!("ws:txt:{page}");
        if let Some(v) = self.cache_get(&ck) {
            return Some(v);
        }
        let url = format!(
            "https://ru.wikisource.org/w/api.php?action=parse&page={}&prop=text&disableeditsection=true&format=json",
            urlencoding_encode(page)
        );
        let resp = self.http.get(&url).header("User-Agent", WIKI_UA).send().await.ok()?;
        let json = resp.json::<Value>().await.ok()?;
        let raw = json["parse"]["text"]["*"].as_str()?;
        let mut paras = Vec::new();
        let mut cursor = raw;
        while let Some(a) = cursor.find("<p") {
            cursor = &cursor[a..];
            let Some(gt) = cursor.find('>') else { break; };
            cursor = &cursor[gt + 1..];
            let Some(end) = cursor.find("</p>") else { break; };
            let clean = strip_html(&cursor[..end]);
            if clean.len() > 12 {
                paras.push(clean);
            }
            cursor = &cursor[end + 4..];
        }
        if paras.is_empty() {
            return None;
        }
        let safe_html = paras.iter().map(|p| format!("<p>{}</p>", escape_html(p))).collect::<Vec<_>>().join("\n");
        let label = page.split('/').skip(1).collect::<Vec<_>>().join(" · ");
        let title = if label.is_empty() { page.to_string() } else { label };
        let out = json!({
            "kind": "text",
            "title": title,
            "chapter_label": title,
            "source": "Викитека RU",
            "html": safe_html,
            "paragraphs": paras
        });
        self.cache_set(ck, out.clone(), 3600 * 12);
        Some(out)
    }

    async fn search_fantlab(&self, q: &str) -> Vec<Value> {
        let url = format!("https://api.fantlab.ru/search-works?q={}&page=1", urlencoding_encode(q));
        let Ok(resp) = self.http.get(&url).send().await else { return vec![]; };
        let Ok(json) = resp.json::<Value>().await else { return vec![]; };
        json["matches"].as_array().into_iter().flatten().take(6).filter_map(|m| {
            let title = m["rusname"].as_str().filter(|s| !s.is_empty()).or_else(|| m["name"].as_str())?;
            let author = m["all_autor_rusname"].as_str().or_else(|| m["all_autor_name"].as_str()).unwrap_or("");
            let ed = m["pic_edition_id"].as_i64().unwrap_or(0);
            let poster = if ed > 0 { proxy_img(&format!("https://fantlab.ru/images/editions/big/{ed}")) } else { String::new() };
            let rating = m["val_midmark"].as_f64().filter(|r| *r > 0.0).map(|r| (r * 10.0).round() / 10.0);
            Some(json!({
                "id": format!("fl:{}", m["work_id"]),
                "aniliberty_id": null, "shikimori_id": null, "mal_id": null,
                "title": title, "title_en": author, "poster": poster,
                "year": m["year"].as_i64(), "kind": "Книга", "status": "Завершена", "is_ongoing": false,
                "rating": rating, "shikimori_rating": rating,
                "episodes_total": null, "episodes_aired": null, "age_rating": "12+",
                "genres": ["Книги", "Фантастика"], "authors": [author],
                "description": null, "publish_day": null, "publish_day_num": null,
                "source": "fantlab", "airing_at": null, "next_episode": null, "reader_mode": "text"
            }))
        }).collect()
    }

    // --- Prestige Pools ---

    fn pick_best(&self, items: &[Value], q: &str) -> Option<Value> {
        let nq = norm(q);
        let bad = ["прототип", "памятник", "истоки", "топят", "рагнарёк", "рагнарек", "зеркало", "иная история", "типа ", "академия", "эпизод", "том ", "антология"];
        let mut best: Option<(i64, Value)> = None;
        for item in items.iter().take(10) {
            let t = item["title"].as_str().unwrap_or("");
            let tl = t.to_lowercase();
            if !bad.iter().any(|b| q.to_lowercase().contains(b)) && bad.iter().any(|b| tl.contains(b)) {
                continue;
            }
            let nt = norm(t);
            let ne = norm(item["title_en"].as_str().unwrap_or(""));
            if nt != nq && !nt.starts_with(&nq) && !ne.starts_with(&nq) && nt.len() > nq.len() * 2 + 4 {
                continue;
            }
            let mut s = 0i64;
            if nt == nq || ne == nq { s += 3000; }
            else if nt.starts_with(&nq) || ne.starts_with(&nq) { s += 700; }
            else if nt.contains(&nq) || ne.contains(&nq) { s += 200; }
            else { continue; }
            s -= ((nt.len() as i64 - nq.len() as i64).abs()) * 6;
            s += (item["rating"].as_f64().unwrap_or(0.0) * 20.0) as i64;
            if best.as_ref().map(|b| s > b.0).unwrap_or(true) {
                best = Some((s, item.clone()));
            }
        }
        best.map(|b| b.1)
    }

    async fn resolve_pool(&self, key: &str, site_id: u8, queries: &[&str], tid: Option<u32>, fallback_types: &[u32]) -> Vec<Value> {
        if let Some(v) = self.cache_get(key) {
            return v.as_array().cloned().unwrap_or_default();
        }
        let mut out = Vec::new();
        let types_slice: Vec<u32> = tid.into_iter().collect();
        for chunk in queries.chunks(4) {
            let futs: Vec<_> = chunk.iter().map(|&q| {
                let ts = types_slice.clone();
                async move {
                    let list = self.cdnlibs_catalog(site_id, 1, &ts, None, None, Some("views"), Some("desc"), Some(q)).await;
                    self.pick_best(&list, q)
                }
            }).collect();
            for res in futures_util::future::join_all(futs).await {
                if let Some(card) = res {
                    out.push(card);
                }
            }
        }
        let extra = self.cdnlibs_catalog(site_id, 1, fallback_types, None, None, Some("views"), Some("desc"), None).await;
        out.extend(extra);
        let clean: Vec<Value> = dedupe_cards(out).into_iter().take(32).collect();
        if !clean.is_empty() {
            self.cache_set(key.to_string(), Value::Array(clean.clone()), 3600 * 6);
        }
        clean
    }

    pub async fn get_prestige_manga(&self) -> Vec<Value> {
        self.resolve_pool(
            "pool:manga",
            1,
            &["Ван Пис", "Бродяга", "Сага о Винланде", "Стальной алхимик", "Атака титанов", "Человек-бензопила", "Ванпанчмен", "Клинок, рассекающий демонов", "Магическая битва", "Тетрадь смерти", "Токийский гуль", "Наруто"],
            Some(1),
            &[1],
        ).await
    }

    pub async fn get_prestige_manhwa(&self) -> Vec<Value> {
        let mut base = self.resolve_pool(
            "pool:manhwa",
            1,
            &["Всеведущий читатель", "Ветролом", "Единственный конец злодейки — смерть", "Элисед", "Милый дом", "Башня Бога", "Лукизм", "Легенда о северном клинке"],
            Some(5),
            &[5],
        ).await;
        let has_solo = base.iter().any(|c| c["title"].as_str().unwrap_or("").to_lowercase().contains("поднятие уровня"));
        if !has_solo {
            if let Some(raw) = self.remanga_search_raw("Поднятие уровня в одиночку", 3).await.first() {
                base.insert(0, self.remanga_to_card(raw));
            }
        }
        dedupe_cards(base)
    }

    pub async fn get_prestige_manhua(&self) -> Vec<Value> {
        self.resolve_pool(
            "pool:manhua",
            1,
            &["Благословение небожителей", "Магистр дьявольского культа", "Боевой континент", "Пик боевых искусств"],
            Some(6),
            &[6],
        ).await
    }

    pub async fn get_prestige_ranobe(&self) -> Vec<Value> {
        self.resolve_pool(
            "pool:ranobe",
            3,
            &["Точка зрения Всеведущего читателя", "Повелитель тайн", "Преподобный Гу", "Теневой раб", "Добро пожаловать в класс превосходства", "Начало после конца", "Восхождение в тени", "Власть книжного червя", "Легендарный механик"],
            None,
            &[10, 11, 12, 13],
        ).await
    }

    pub async fn get_mixed_home_pool(&self) -> Vec<Value> {
        let (manga, manhwa, ranobe) = tokio::join!(
            self.get_prestige_manga(),
            self.get_prestige_manhwa(),
            self.get_prestige_ranobe()
        );
        let books = self.get_prestige_books();
        let max_len = manga.len().max(manhwa.len()).max(ranobe.len()).max(books.len());
        let mut out = Vec::new();
        for i in 0..max_len {
            if let Some(x) = manga.get(i) { out.push(x.clone()); }
            if let Some(x) = manhwa.get(i) { out.push(x.clone()); }
            if let Some(x) = ranobe.get(i) { out.push(x.clone()); }
            if let Some(x) = books.get(i) { out.push(x.clone()); }
        }
        dedupe_cards(out)
    }

    pub async fn catalog(&self, f: CatalogFilter) -> Value {
        let page = f.page.max(1);
        let limit = f.limit.clamp(8, 48);
        let kind = f.kind.as_deref().unwrap_or("").to_uppercase();
        let sorting = f.sorting.as_deref().unwrap_or("POPULAR_DESC").to_uppercase();
        let status = f.status.as_deref().unwrap_or("").to_lowercase();
        let status_id = if status == "ongoing" { Some(1) } else if status == "completed" { Some(2) } else { None };
        let (sb, st) = match sorting.as_str() {
            "FRESH_AT_DESC" => ("last_chapter_at", "desc"),
            "YEAR_DESC" => ("releaseDate", "desc"),
            "YEAR_ASC" => ("releaseDate", "asc"),
            _ => ("views", "desc"),
        };

        if let Some(col) = f.season.as_deref().filter(|s| !s.is_empty()) {
            let mut pool = match col {
                "top_manga" => self.get_prestige_manga().await,
                "top_manhwa" => self.get_prestige_manhwa().await,
                "top_manhua" => self.get_prestige_manhua().await,
                "top_ranobe" => self.get_prestige_ranobe().await,
                "top_books" => self.get_prestige_books(),
                "classics" => self.get_prestige_books().into_iter().filter(|b| b["year"].as_i64().unwrap_or(2025) < 1970 || matches_genre(b, 16)).collect(),
                "fresh" => {
                    let days = self.schedule_season().await;
                    dedupe_cards(days.as_array().into_iter().flatten().flat_map(|d| d["items"].as_array().cloned().unwrap_or_default()).collect())
                }
                "romance" => {
                    let (m, r) = tokio::join!(
                        self.cdnlibs_catalog(1, page, &[], Some(5), None, Some("views"), Some("desc"), None),
                        self.cdnlibs_catalog(3, page, &[], Some(5), None, Some("views"), Some("desc"), None)
                    );
                    dedupe_cards([m, r, self.get_prestige_books().into_iter().filter(|b| matches_genre(b, 5)).collect()].concat())
                }
                "isekai" => {
                    let (r, m) = tokio::join!(
                        self.cdnlibs_catalog(3, page, &[], Some(11), None, Some("views"), Some("desc"), None),
                        self.cdnlibs_catalog(1, page, &[], Some(11), None, Some("views"), Some("desc"), None)
                    );
                    dedupe_cards([r, m].concat())
                }
                _ => self.get_mixed_home_pool().await,
            };
            if let Some(gid) = f.genre_id { pool.retain(|c| matches_genre(c, gid)); }
            if status == "ongoing" { pool.retain(|c| c["is_ongoing"].as_bool().unwrap_or(false)); }
            if status == "completed" { pool.retain(|c| !c["is_ongoing"].as_bool().unwrap_or(false)); }
            if let Some(y) = f.year { pool.retain(|c| c["year"].as_i64() == Some(y as i64)); }
            pool = sort_cards(pool, Some(&sorting));
            let total = pool.len();
            let start = ((page as usize) - 1) * limit;
            let slice: Vec<Value> = pool.into_iter().skip(start).take(limit).collect();
            return json!({"page": page, "total_pages": ((total + limit - 1) / limit).max(1), "total": total, "items": slice});
        }

        if kind == "BOOK" {
            let mut books = self.get_prestige_books();
            if let Some(gid) = f.genre_id { books.retain(|b| matches_genre(b, gid)); }
            if let Some(y) = f.year { books.retain(|b| b["year"].as_i64().map(|by| (by - y as i64).abs() <= 5).unwrap_or(false)); }
            books = sort_cards(books, Some(&sorting));
            let total = books.len();
            let start = ((page as usize) - 1) * limit;
            let slice: Vec<Value> = books.into_iter().skip(start).take(limit).collect();
            return json!({"page": page, "total_pages": ((total + limit - 1) / limit).max(1), "total": total, "items": slice});
        }

        let has_narrow = f.genre_id.is_some() || status_id.is_some() || f.year.is_some() || page > 1 || sorting == "FRESH_AT_DESC" || sorting == "YEAR_DESC" || sorting == "YEAR_ASC";

        if kind == "RANOBE" {
            let live = self.cdnlibs_catalog(3, page, &[], f.genre_id, status_id, Some(sb), Some(st), None).await;
            let mut items = if !has_narrow && page == 1 {
                dedupe_cards([self.get_prestige_ranobe().await, live].concat())
            } else {
                live
            };
            if sorting == "RATING_DESC" { items = sort_cards(items, Some("RATING_DESC")); }
            if let Some(y) = f.year { items.retain(|c| c["year"].as_i64() == Some(y as i64)); }
            return json!({"page": page, "total_pages": 40, "total": 960, "items": items.into_iter().take(limit).collect::<Vec<_>>()});
        }

        if kind == "MANGA" || kind == "MANHWA" || kind == "MANHUA" {
            let tid = if kind == "MANGA" { 1 } else if kind == "MANHWA" { 5 } else { 6 };
            let live = self.cdnlibs_catalog(1, page, &[tid], f.genre_id, status_id, Some(sb), Some(st), None).await;
            let mut items = if !has_narrow && page == 1 {
                let p = if kind == "MANGA" { self.get_prestige_manga().await } else if kind == "MANHWA" { self.get_prestige_manhwa().await } else { self.get_prestige_manhua().await };
                dedupe_cards([p, live].concat())
            } else {
                live
            };
            if sorting == "RATING_DESC" { items = sort_cards(items, Some("RATING_DESC")); }
            if let Some(y) = f.year { items.retain(|c| c["year"].as_i64() == Some(y as i64)); }
            return json!({"page": page, "total_pages": 60, "total": 1440, "items": items.into_iter().take(limit).collect::<Vec<_>>()});
        }

        if !has_narrow && page == 1 {
            let mut pool = self.get_mixed_home_pool().await;
            if sorting == "RATING_DESC" { pool = sort_cards(pool, Some("RATING_DESC")); }
            return json!({"page": 1, "total_pages": 50, "total": 1200, "items": pool.into_iter().take(limit).collect::<Vec<_>>()});
        }

        let (ml, rl) = tokio::join!(
            self.cdnlibs_catalog(1, page, &[], f.genre_id, status_id, Some(sb), Some(st), None),
            self.cdnlibs_catalog(3, page, &[], f.genre_id, status_id, Some(sb), Some(st), None)
        );
        let mut books = if page == 1 && status_id.is_none() { self.get_prestige_books() } else { vec![] };
        if let Some(gid) = f.genre_id { books.retain(|b| matches_genre(b, gid)); }
        let max_n = ml.len().max(rl.len()).max(books.len());
        let mut out = Vec::new();
        for i in 0..max_n {
            if let Some(x) = ml.get(i) { out.push(x.clone()); }
            if let Some(x) = rl.get(i) { out.push(x.clone()); }
            if let Some(x) = books.get(i) { out.push(x.clone()); }
        }
        let mut items = dedupe_cards(out);
        if let Some(y) = f.year { items.retain(|c| c["year"].as_i64() == Some(y as i64)); }
        if sorting == "RATING_DESC" || sorting == "YEAR_DESC" || sorting == "YEAR_ASC" {
            items = sort_cards(items, Some(&sorting));
        }
        json!({"page": page, "total_pages": 50, "total": 1200, "items": items.into_iter().take(limit).collect::<Vec<_>>()})
    }

    pub async fn search(&self, q: &str) -> Vec<Value> {
        let qt = q.trim();
        if qt.is_empty() {
            return vec![];
        }
        let nq = norm(qt);
        let book_hits: Vec<Value> = self.books.iter()
            .filter(|b| norm(&b.title).contains(&nq) || norm(&b.title_en).contains(&nq) || norm(&b.author).contains(&nq))
            .map(|b| self.book_to_card(b))
            .collect();

        let (ml, rl, rm_raw, fl) = tokio::join!(
            self.cdnlibs_catalog(1, 1, &[], None, None, Some("views"), Some("desc"), Some(qt)),
            self.cdnlibs_catalog(3, 1, &[], None, None, Some("views"), Some("desc"), Some(qt)),
            self.remanga_search_raw(qt, 8),
            self.search_fantlab(qt)
        );
        let rm: Vec<Value> = rm_raw.iter().map(|r| self.remanga_to_card(r)).collect();
        let mut all = dedupe_cards([book_hits, ml, rl, rm, fl].concat());
        all.sort_by(|a, b| {
            let sc = |c: &Value| -> i64 {
                let nt = norm(c["title"].as_str().unwrap_or(""));
                let ne = norm(c["title_en"].as_str().unwrap_or(""));
                let mut pts = 0i64;
                if nt == nq || ne == nq { pts += 1000; }
                else if nt.starts_with(&nq) || ne.starts_with(&nq) { pts += 450; }
                else if nt.contains(&nq) || ne.contains(&nq) { pts += 180; }
                pts += (c["rating"].as_f64().unwrap_or(7.0) * 12.0) as i64;
                pts
            };
            sc(b).cmp(&sc(a))
        });
        all.into_iter().take(40).collect()
    }

    pub async fn schedule_season(&self) -> Value {
        if let Some(v) = self.cache_get("sched:v1") {
            return v;
        }
        let mut entries: Vec<(i64, String, Value)> = Vec::new();
        let (rm_r, ml_r, rl_r) = tokio::join!(
            self.http.get("https://api.remanga.org/api/v2/titles/last-chapters/?count=24&page=1").header("Referer", "https://remanga.org/").send(),
            self.http.get("https://api.lib.social/api/latest-updates?site_id=1&page=1").header("Site-Id", "1").header("Referer", "https://mangalib.me/").send(),
            self.http.get("https://api.lib.social/api/latest-updates?site_id=3&page=1").header("Site-Id", "3").header("Referer", "https://ranobelib.me/").send()
        );
        if let Ok(r) = rm_r {
            if let Ok(j) = r.json::<Value>().await {
                for row in j["results"].as_array().into_iter().flatten() {
                    if let Some(t) = row.get("title") {
                        let mut card = self.remanga_to_card(t);
                        let dt_str = row["upload_date"].as_str().unwrap_or("");
                        let ts = DateTime::parse_from_rfc3339(dt_str).map(|d| d.timestamp()).unwrap_or_else(|_| Utc::now().timestamp());
                        let dk = dt_str.get(0..10).unwrap_or("2026-12-25").to_string();
                        let ch_lbl = format!("Том {} · Глава {}", row["tome"].as_i64().unwrap_or(1), row["chapter"].as_str().unwrap_or(""));
                        card["latest_chapter_label"] = json!(ch_lbl);
                        card["airing_at"] = json!(ts);
                        entries.push((ts, dk, card));
                    }
                }
            }
        }
        for (sid, res) in [(1u8, ml_r), (3u8, rl_r)] {
            if let Ok(r) = res {
                if let Ok(j) = r.json::<Value>().await {
                    for row in j["data"].as_array().into_iter().flatten() {
                        let m = row.get("manga").unwrap_or(row);
                        if m["slug_url"].as_str().is_none() { continue; }
                        let mut card = self.cdnlibs_to_card(sid, m);
                        let dt_str = row["last_chapter_at"].as_str().or_else(|| row["created_at"].as_str()).unwrap_or("");
                        let ts = DateTime::parse_from_rfc3339(dt_str).map(|d| d.timestamp()).unwrap_or_else(|_| Utc::now().timestamp());
                        let dk = dt_str.get(0..10).unwrap_or("2026-12-25").to_string();
                        card["latest_chapter_label"] = json!("Новая глава");
                        card["airing_at"] = json!(ts);
                        entries.push((ts, dk, card));
                    }
                }
            }
        }
        entries.sort_by(|a, b| b.0.cmp(&a.0));
        let mut by_date: HashMap<String, Vec<Value>> = HashMap::new();
        for (_, dk, card) in entries {
            by_date.entry(dk).or_default().push(card);
        }
        let mut keys: Vec<String> = by_date.keys().cloned().collect();
        keys.sort_by(|a, b| b.cmp(a));
        let today = Local::now().format("%Y-%m-%d").to_string();
        let months = ["января","февраля","марта","апреля","мая","июня","июля","августа","сентября","октября","ноября","декабря"];
        let days: Vec<Value> = keys.into_iter().take(7).enumerate().map(|(i, dk)| {
            let parts: Vec<usize> = dk.split('-').filter_map(|s| s.parse().ok()).collect();
            let lbl = if parts.len() == 3 { format!("{} {}", parts[2], months.get(parts[1].saturating_sub(1)).unwrap_or(&"")) } else { dk.clone() };
            let name = if dk == today { format!("Сегодня · {lbl}") } else { lbl };
            let items: Vec<Value> = dedupe_cards(by_date.remove(&dk).unwrap_or_default()).into_iter().take(18).collect();
            json!({"day_num": i + 1, "day_name": name, "items": items})
        }).collect();
        let val = Value::Array(days);
        self.cache_set("sched:v1".to_string(), val.clone(), 600);
        val
    }

    pub async fn anime_details(&self, id: &str) -> Option<Value> {
        if let Some(slug) = id.strip_prefix("bk:") {
            let b = self.books.iter().find(|x| x.slug == slug)?;
            let mut card = self.book_to_card(b);
            let trans = self.book_translations(b).await;
            let eps = trans.first().and_then(|t| t["episodes"].as_array()).cloned().unwrap_or_default();
            if !eps.is_empty() {
                card["episodes_total"] = json!(eps.len());
                card["episodes_aired"] = json!(eps.len());
            }
            let chars: Vec<Value> = b.characters.as_ref().into_iter().flatten().map(|c| {
                json!({"name": c.name, "native_name": b.title, "role": c.role, "image": null, "voice_actor": b.author})
            }).collect();
            return Some(json!({
                "card": card,
                "banner": card["poster"],
                "studios": [b.author],
                "facts": [format!("Автор: {}", b.author), format!("Год: {}", b.year)],
                "characters": chars,
                "voice_team": trans.iter().map(|t| json!({"nickname": t["provider"], "role": t["quality"]})).collect::<Vec<_>>(),
                "franchises": [],
                "episodes": eps,
                "average_duration": null,
                "season": b.year.to_string(),
                "directors": [b.author]
            }));
        }

        if id.starts_with("ml:") || id.starts_with("rl:") {
            let sid = if id.starts_with("rl:") { 3u8 } else { 1u8 };
            let slug = &id[3..];
            let (det, (eps, teams)) = tokio::join!(
                self.cdnlibs_detail(sid, slug),
                self.cdnlibs_chapters(sid, slug)
            );
            let detail = det?;
            let mut card = self.cdnlibs_to_card(sid, &detail);
            if !eps.is_empty() {
                card["episodes_aired"] = json!(eps.len());
                card["episodes_total"] = json!(eps.len());
            }
            let bg = detail["background"]["url"].as_str().map(proxy_img);
            let authors = card["authors"].as_array().cloned().unwrap_or_default();
            return Some(json!({
                "card": card,
                "banner": bg,
                "studios": authors,
                "facts": [format!("Глав в базе: {}", eps.len())],
                "characters": [],
                "voice_team": teams.iter().map(|t| json!({"nickname": t, "role": "Переводчик"})).collect::<Vec<_>>(),
                "franchises": [],
                "episodes": eps,
                "average_duration": null,
                "season": card["year"].as_i64().map(|y| y.to_string())
            }));
        }

        if let Some(dir) = id.strip_prefix("rm:") {
            let (det, trans) = tokio::join!(
                self.remanga_title(dir),
                self.remanga_translations_for_dir(dir)
            );
            let detail = det?;
            let card = self.remanga_to_card(&detail);
            let eps = trans.first().and_then(|t| t["episodes"].as_array()).cloned().unwrap_or_default();
            return Some(json!({
                "card": card,
                "banner": null,
                "studios": [],
                "facts": [format!("Глав на ReManga: {}", eps.len())],
                "characters": [],
                "voice_team": trans.iter().map(|t| json!({"nickname": t["title"], "role": t["quality"]})).collect::<Vec<_>>(),
                "franchises": [],
                "episodes": eps,
                "average_duration": null,
                "season": card["year"].as_i64().map(|y| y.to_string())
            }));
        }

        if let Some(wid) = id.strip_prefix("fl:") {
            let resp = self.http.get(format!("https://api.fantlab.ru/work/{}", urlencoding_encode(wid))).send().await.ok()?;
            let w = resp.json::<Value>().await.ok()?;
            let title = w["work_name"].as_str().unwrap_or("Книга");
            let authors: Vec<String> = w["authors"].as_array().into_iter().flatten().filter_map(|a| a["name"].as_str().map(String::from)).collect();
            let poster = w["image"].as_str().map(|p| proxy_img(&format!("https://fantlab.ru{p}"))).unwrap_or_default();
            let rating = w["rating"]["rating"].as_str().and_then(|s| s.parse::<f64>().ok()).or_else(|| w["rating"]["rating"].as_f64());
            let card = json!({
                "id": id, "aniliberty_id": null, "shikimori_id": null, "mal_id": null,
                "title": title, "title_en": authors.join(", "), "poster": poster,
                "year": w["work_year"].as_i64(), "kind": "Книга", "status": "Завершена", "is_ongoing": false,
                "rating": rating, "shikimori_rating": rating, "episodes_total": null, "episodes_aired": null,
                "age_rating": "12+", "genres": ["Книги"], "authors": authors,
                "description": w["work_description"].as_str().map(strip_html),
                "publish_day": null, "publish_day_num": null, "source": "fantlab",
                "airing_at": null, "next_episode": null, "reader_mode": "text"
            });
            return Some(json!({
                "card": card, "banner": card["poster"], "studios": authors,
                "facts": [], "characters": [], "voice_team": [], "franchises": [], "episodes": [],
                "average_duration": null, "season": null
            }));
        }

        // Seamless cloud fallback for shm:/shr:/md: IDs synced from Web!
        let fb = format!("{VERCEL_FALLBACK}/api/anime/{}", urlencoding_encode(id));
        if let Ok(resp) = self.http.get(&fb).timeout(Duration::from_secs(10)).send().await {
            if let Ok(j) = resp.json::<Value>().await {
                if let Some(d) = j.get("details") {
                    return Some(d.clone());
                }
            }
        }
        None
    }

    pub async fn anime_extra(&self, id: &str) -> Value {
        if let Some(slug) = id.strip_prefix("bk:") {
            if let Some(b) = self.books.iter().find(|x| x.slug == slug) {
                let chars: Vec<Value> = b.characters.as_ref().into_iter().flatten().map(|c| {
                    json!({"name": c.name, "native_name": b.title, "role": c.role, "image": null, "voice_actor": b.author})
                }).collect();
                return json!({"banner": null, "studios": [b.author], "characters": chars, "facts": []});
            }
        }
        let ck = format!("extra:{id}");
        if let Some(v) = self.cache_get(&ck) {
            return v;
        }
        let Some(det) = self.anime_details(id).await else {
            return json!({"banner": null, "studios": [], "characters": [], "facts": []});
        };
        let title_ru = det["card"]["title"].as_str().unwrap_or("");
        let title_en = det["card"]["title_en"].as_str().unwrap_or(title_ru);
        let is_novel = id.starts_with("rl:") || id.starts_with("shr:");

        // Query AniList GraphQL for HD banner + characters!
        let query = if is_novel {
            "query($s:String){Media(search:$s,type:MANGA,format:NOVEL,sort:SEARCH_MATCH){bannerImage characters(perPage:14,sort:[ROLE,FAVOURITES_DESC]){edges{role node{name{full native} image{large}}}}}}"
        } else {
            "query($s:String){Media(search:$s,type:MANGA,sort:SEARCH_MATCH){bannerImage characters(perPage:14,sort:[ROLE,FAVOURITES_DESC]){edges{role node{name{full native} image{large}}}}}}"
        };
        let mut banner: Option<String> = None;
        let mut chars: Vec<Value> = Vec::new();
        if let Ok(resp) = self.http.post("https://graphql.anilist.co")
            .json(&json!({"query": query, "variables": {"s": title_en}}))
            .timeout(Duration::from_secs(6))
            .send()
            .await
        {
            if let Ok(j) = resp.json::<Value>().await {
                if let Some(m) = j["data"]["Media"].as_object() {
                    banner = m.get("bannerImage").and_then(|v| v.as_str()).map(String::from);
                    for e in m.get("characters").and_then(|c| c["edges"].as_array()).into_iter().flatten() {
                        if let Some(name) = e["node"]["name"]["full"].as_str() {
                            chars.push(json!({
                                "name": name,
                                "native_name": e["node"]["name"]["native"].as_str(),
                                "role": if e["role"].as_str() == Some("MAIN") { "Главный герой" } else { "Второстепенный" },
                                "image": e["node"]["image"]["large"].as_str(),
                                "voice_actor": null
                            }));
                        }
                    }
                }
            }
        }
        // Prefer Shikimori Russian characters if found
        let ep_name = if is_novel { "ranobe" } else { "mangas" };
        if let Ok(sr) = self.http.get(format!("https://shikimori.one/api/{ep_name}?search={}&limit=2", urlencoding_encode(title_ru)))
            .header("User-Agent", WIKI_UA)
            .timeout(Duration::from_secs(6))
            .send()
            .await
        {
            if let Ok(arr) = sr.json::<Vec<Value>>().await {
                if let Some(sid) = arr.first().and_then(|x| x["id"].as_i64()) {
                    if let Ok(rr) = self.http.get(format!("https://shikimori.one/api/{ep_name}/{sid}/roles"))
                        .header("User-Agent", WIKI_UA)
                        .timeout(Duration::from_secs(6))
                        .send()
                        .await
                    {
                        if let Ok(roles) = rr.json::<Vec<Value>>().await {
                            let mut sh_chars = Vec::new();
                            for r in roles.into_iter().take(16) {
                                let ch = &r["character"];
                                let Some(name) = ch["russian"].as_str().filter(|s| !s.is_empty()).or_else(|| ch["name"].as_str()) else { continue; };
                                let img = ch["image"]["original"].as_str().map(|p| {
                                    proxy_img(&if p.starts_with("http") { p.to_string() } else { format!("https://shikimori.one{p}") })
                                });
                                let is_main = r["roles"].as_array().map(|a| a.iter().any(|x| x.as_str() == Some("Main"))).unwrap_or(false);
                                sh_chars.push(json!({
                                    "name": name,
                                    "native_name": ch["name"].as_str(),
                                    "role": if is_main { "Главный герой" } else { "Второстепенный" },
                                    "image": img,
                                    "voice_actor": null
                                }));
                            }
                            if !sh_chars.is_empty() {
                                chars = sh_chars;
                            }
                        }
                    }
                }
            }
        }
        let out = json!({"banner": banner, "studios": [], "characters": chars, "facts": []});
        self.cache_set(ck, out.clone(), 3600 * 6);
        out
    }

    async fn book_translations(&self, b: &CuratedBook) -> Vec<Value> {
        let mut out = Vec::new();
        if let Some(id) = b.ilibrary_id {
            let eps = self.ilibrary_chapters(id).await;
            if !eps.is_empty() {
                out.push(json!({
                    "id": format!("ilibrary:{id}"),
                    "provider": "iLibrary.ru",
                    "title": "iLibrary · Полный текст (RU)",
                    "kind": "text",
                    "quality": format!("{} глав онлайн", eps.len()),
                    "episodes_count": eps.len(),
                    "embed_url": null,
                    "episodes": eps
                }));
            }
        }
        if let Some(page) = &b.wikisource_page {
            let eps = self.wikisource_chapters(page).await;
            if !eps.is_empty() {
                out.push(json!({
                    "id": format!("wikisource:{}", urlencoding_encode(page)),
                    "provider": "Викитека",
                    "title": "Викитека RU · Полный текст",
                    "kind": "text",
                    "quality": format!("{} глав онлайн", eps.len()),
                    "episodes_count": eps.len(),
                    "embed_url": null,
                    "episodes": eps
                }));
            }
        }
        out
    }

    pub async fn translations(&self, id: &str) -> Value {
        let mut list: Vec<Value> = Vec::new();
        let mut mode = "images";

        if let Some(slug) = id.strip_prefix("rl:") {
            mode = "text";
            let (eps, teams) = self.cdnlibs_chapters(3, slug).await;
            if !eps.is_empty() {
                let team = teams.first().map(|s| format!("RanobeLib · {s}")).unwrap_or_else(|| "RanobeLib · Русский перевод".to_string());
                list.push(json!({
                    "id": format!("ranobelib:{slug}"),
                    "provider": "RanobeLib",
                    "title": team,
                    "kind": "text",
                    "quality": format!("{} глав · Текст", eps.len()),
                    "episodes_count": eps.len(),
                    "embed_url": null,
                    "episodes": eps
                }));
            }
        } else if let Some(dir) = id.strip_prefix("rm:") {
            list.extend(self.remanga_translations_for_dir(dir).await);
        } else if let Some(slug) = id.strip_prefix("ml:") {
            let (ml_eps, ml_teams) = self.cdnlibs_chapters(1, slug).await;
            if !ml_eps.is_empty() {
                let team = ml_teams.first().map(|s| format!("MangaLib · {s}")).unwrap_or_else(|| "MangaLib · Русский перевод".to_string());
                list.push(json!({
                    "id": format!("mangalib:{slug}"),
                    "provider": "MangaLib",
                    "title": team,
                    "kind": "images",
                    "quality": format!("{} глав · HD (RU)", ml_eps.len()),
                    "episodes_count": ml_eps.len(),
                    "embed_url": null,
                    "episodes": ml_eps
                }));
            }
            let det = self.cdnlibs_detail(1, slug).await;
            let slug_words = slug.split("--").nth(1).unwrap_or(slug).replace(['-', '_'], " ");
            let mut queries = Vec::new();
            if let Some(d) = &det {
                if let Some(s) = d["rus_name"].as_str().filter(|s| !s.is_empty()) { queries.push(s.to_string()); }
                if let Some(s) = d["eng_name"].as_str().filter(|s| !s.is_empty()) { queries.push(s.to_string()); }
            }
            if !slug_words.is_empty() { queries.push(slug_words); }
            let nqs: Vec<String> = queries.iter().map(|s| norm(s)).collect();
            for q in queries.iter().take(2) {
                let hits = self.remanga_search_raw(q, 6).await;
                let exact_hit = hits.iter().find(|h| {
                    let m1 = norm(h["main_name"].as_str().unwrap_or(""));
                    let m2 = norm(h["secondary_name"].as_str().unwrap_or(""));
                    let m3 = norm(h["en_name"].as_str().unwrap_or(""));
                    nqs.iter().any(|nq| !nq.is_empty() && (m1 == *nq || m2 == *nq || m3 == *nq))
                });
                if let Some(dir) = exact_hit.and_then(|h| h["dir"].as_str()) {
                    list.extend(self.remanga_translations_for_dir(dir).await);
                    break;
                }
            }
        } else if let Some(slug) = id.strip_prefix("bk:") {
            mode = "text";
            if let Some(b) = self.books.iter().find(|x| x.slug == slug) {
                list.extend(self.book_translations(b).await);
            }
        } else {
            // Cloud fallback for shm:/shr:/md: IDs synced from Web!
            let fb = format!("{VERCEL_FALLBACK}/api/anime/{}/translations", urlencoding_encode(id));
            if let Ok(resp) = self.http.get(&fb).timeout(Duration::from_secs(10)).send().await {
                if let Ok(j) = resp.json::<Value>().await {
                    return j;
                }
            }
        }

        let rec = list.first().and_then(|t| t["id"].as_str()).map(String::from);
        json!({
            "anime_id": id,
            "shikimori_id": null,
            "kodik_status": if list.is_empty() { "local_ready" } else { "active" },
            "kodik_mode": mode,
            "kodik_message": if list.is_empty() { Some("Откройте свой файл .fb2 / .epub / .txt / .cbz прямо в встроенной читалке ReadRust!") } else { None },
            "recommended_id": rec,
            "translations": list
        })
    }

    pub async fn chapter_content(
        &self,
        source: &str,
        id: Option<&str>,
        slug: Option<&str>,
        vol: Option<&str>,
        num: Option<&str>,
        branch: Option<&str>,
    ) -> Option<Value> {
        match source {
            "mangalib" => {
                let slug = slug?;
                let vol = vol.unwrap_or("1");
                let num = num.unwrap_or("1");
                let mut qs = format!("number={}&volume={}", urlencoding_encode(num), urlencoding_encode(vol));
                if let Some(b) = branch { if !b.is_empty() { qs.push_str(&format!("&branch_id={}", urlencoding_encode(b))); } }
                let url = format!("https://api.lib.social/api/manga/{}/chapter?{qs}", urlencoding_encode(slug));
                let resp = self.http.get(&url)
                    .header("Site-Id", "1")
                    .header("Origin", "https://mangalib.me")
                    .header("Referer", "https://mangalib.me/")
                    .timeout(Duration::from_secs(12))
                    .send().await.ok()?;
                if !resp.status().is_success() { return None; }
                let j: Value = resp.json().await.ok()?;
                let d = j.get("data")?;
                let mut pages: Vec<String> = Vec::new();
                if let Some(arr) = d["pages"].as_array() {
                    for p in arr {
                        if let Some(u) = p["url"].as_str() {
                            let full = if u.starts_with("http") {
                                u.to_string()
                            } else {
                                format!("https://img3.cdnrulib.link/{}", u.trim_start_matches('/'))
                            };
                            pages.push(proxy_img(&full));
                        }
                    }
                }
                if pages.is_empty() { return None; }
                let label = format!("Том {vol} · Глава {num}");
                Some(json!({
                    "kind": "images",
                    "title": label,
                    "chapter_label": label,
                    "source": "MangaLib",
                    "pages": pages
                }))
            }
            "remanga" => self.remanga_chapter_pages(id?).await,
            "ranobelib" => self.ranobelib_chapter_content(slug?, vol.unwrap_or("1"), num.unwrap_or("1"), branch).await,
            "ilibrary" => {
                let mut sp = id?.splitn(2, ':');
                let bid = sp.next()?.parse::<i64>().ok()?;
                let part = sp.next().unwrap_or("p.1");
                self.ilibrary_chapter_content(bid, part).await
            }
            "wikisource" => self.wikisource_content(id?).await,
            _ => {
                // Relay MangaDex or cloud-synced sources seamlessly through Vercel edge
                let mut qs = format!("source={}", urlencoding_encode(source));
                if let Some(v) = id { qs.push_str(&format!("&id={}", urlencoding_encode(v))); }
                if let Some(v) = slug { qs.push_str(&format!("&slug={}", urlencoding_encode(v))); }
                if let Some(v) = vol { qs.push_str(&format!("&vol={}", urlencoding_encode(v))); }
                if let Some(v) = num { qs.push_str(&format!("&num={}", urlencoding_encode(v))); }
                let fb = format!("{VERCEL_FALLBACK}/api/chapter?{qs}");
                let resp = self.http.get(&fb).timeout(Duration::from_secs(12)).send().await.ok()?;
                if !resp.status().is_success() { return None; }
                resp.json::<Value>().await.ok()
            }
        }
    }
}
