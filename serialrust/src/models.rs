use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GenreInfo {
    pub id: i64,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnimeCard {
    pub id: String,
    pub aniliberty_id: Option<i64>,
    pub shikimori_id: Option<i64>,
    pub mal_id: Option<i64>,
    #[serde(default)]
    pub imdb_id: Option<String>,
    #[serde(default)]
    pub kinopoisk_id: Option<i64>,
    #[serde(default)]
    pub tmdb_id: Option<i64>,
    pub title: String,
    pub title_en: Option<String>,
    pub poster: String,
    pub year: Option<i32>,
    pub kind: String,
    pub status: String,
    pub is_ongoing: bool,
    pub rating: Option<f64>,
    pub shikimori_rating: Option<f64>,
    #[serde(default)]
    pub kinopoisk_rating: Option<f64>,
    pub episodes_total: Option<i32>,
    pub episodes_aired: Option<i32>,
    pub age_rating: Option<String>,
    pub genres: Vec<String>,
    #[serde(default)]
    pub countries: Vec<String>,
    pub description: Option<String>,
    pub publish_day: Option<String>,
    pub publish_day_num: Option<i32>,
    pub source: String,
    #[serde(default)]
    pub airing_at: Option<i64>,
    #[serde(default)]
    pub next_episode: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TimeSkip {
    pub start: Option<f64>,
    pub stop: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EpisodeInfo {
    pub number: f64,
    pub title: String,
    pub preview: Option<String>,
    pub duration: Option<i64>,
    pub opening: Option<TimeSkip>,
    pub ending: Option<TimeSkip>,
    pub hls_480: Option<String>,
    pub hls_720: Option<String>,
    pub hls_1080: Option<String>,
    pub hls_4k: Option<String>,
    #[serde(default)]
    pub mp4_480: Option<String>,
    #[serde(default)]
    pub mp4_720: Option<String>,
    pub embed_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CharacterInfo {
    pub name: String,
    pub native_name: Option<String>,
    pub role: String,
    pub image: Option<String>,
    pub voice_actor: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VoiceMember {
    pub nickname: String,
    pub role: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FranchiseItem {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnimeExtra {
    pub banner: Option<String>,
    pub studios: Vec<String>,
    pub characters: Vec<CharacterInfo>,
    pub facts: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnimeDetails {
    pub card: AnimeCard,
    pub banner: Option<String>,
    pub studios: Vec<String>,
    pub facts: Vec<String>,
    pub characters: Vec<CharacterInfo>,
    pub voice_team: Vec<VoiceMember>,
    pub franchises: Vec<FranchiseItem>,
    pub episodes: Vec<EpisodeInfo>,
    pub average_duration: Option<i32>,
    pub season: Option<String>,
    #[serde(default)]
    pub slogan: Option<String>,
    #[serde(default)]
    pub budget: Option<String>,
    #[serde(default)]
    pub box_office: Option<String>,
    #[serde(default)]
    pub directors: Vec<String>,
    #[serde(default)]
    pub trailer_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TranslationOption {
    pub id: String,
    pub provider: String, // "alloha" | "collaps" | "kodik" | "vidfast" | "vidlink" | "vidsrc" | "vidrock" | "vidzee" | "autoembed" | "superembed" | "embed2" | "nontongo"
    pub title: String,
    pub kind: String, // "voice" | "subtitles" | "multi"
    pub quality: String,
    pub episodes_count: i32,
    pub embed_url: Option<String>,
    pub episodes: Vec<EpisodeInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TranslationsResponse {
    pub anime_id: String,
    pub shikimori_id: Option<i64>,
    pub kodik_status: String,
    pub kodik_mode: String,
    pub kodik_message: Option<String>,
    pub recommended_id: Option<String>,
    pub translations: Vec<TranslationOption>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CatalogPage {
    pub page: u32,
    pub total_pages: u32,
    pub total: u32,
    pub items: Vec<AnimeCard>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScheduleDay {
    pub day_num: i32,
    pub day_name: String,
    pub items: Vec<AnimeCard>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecommendationItem {
    pub anime: AnimeCard,
    pub match_score: i32,
    pub reasons: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibraryEntry {
    pub anime_id: String,
    pub title: String,
    pub poster: String,
    pub status: String,
    pub is_favorite: bool,
    pub score: Option<u8>,
    pub genres: Vec<String>,
    pub notes: Option<String>,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WatchHistoryEntry {
    pub anime_id: String,
    pub title: String,
    pub poster: String,
    pub episode_number: f64,
    pub episode_title: String,
    pub position_sec: f64,
    pub duration_sec: f64,
    pub translation_id: String,
    pub translation_title: String,
    pub genres: Vec<String>,
    pub watched_count: u32,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CollectionItem {
    pub anime_id: String,
    pub title: String,
    pub poster: String,
    pub year: Option<i32>,
    pub rating: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Collection {
    pub id: String,
    pub name: String,
    pub description: String,
    pub color: String,
    pub items: Vec<CollectionItem>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TierItem {
    pub anime_id: String,
    pub title: String,
    pub poster: String,
    pub comment: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TierRow {
    pub label: String,
    pub color: String,
    pub items: Vec<TierItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TierList {
    pub id: String,
    pub name: String,
    pub description: String,
    pub rows: Vec<TierRow>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppStats {
    pub total_episodes_watched: u32,
    pub total_watch_minutes: u32,
    pub max_marathon_streak: u32,
    pub current_marathon_streak: u32,
    pub night_owl_watched: bool,
    #[serde(default)]
    pub early_bird_watched: bool,
    pub watch_parties_joined: u32,
    #[serde(default)]
    pub popout_opened: u32,
    #[serde(default)]
    pub backups_exported: u32,
    #[serde(default)]
    pub random_picks: u32,
    #[serde(default = "default_heatmap")]
    pub activity_heatmap: [[u32; 7]; 4],
    #[serde(default = "default_monthly")]
    pub monthly_episodes: [u32; 12],
}

fn default_heatmap() -> [[u32; 7]; 4] {
    [[0; 7]; 4]
}

fn default_monthly() -> [u32; 12] {
    [0; 12]
}

impl Default for AppStats {
    fn default() -> Self {
        Self {
            total_episodes_watched: 0,
            total_watch_minutes: 0,
            max_marathon_streak: 0,
            current_marathon_streak: 0,
            night_owl_watched: false,
            early_bird_watched: false,
            watch_parties_joined: 0,
            popout_opened: 0,
            backups_exported: 0,
            random_picks: 0,
            activity_heatmap: default_heatmap(),
            monthly_episodes: default_monthly(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalProfile {
    #[serde(default)]
    pub look: Option<serde_json::Value>,
    pub nickname: String,
    pub bio: String,
    pub avatar_url: String,
    pub banner_url: String,
    pub style_mode: String,
    #[serde(default = "default_profile_page_theme")]
    pub page_theme_mode: String,
    pub accent_color: String,
    pub gradient_from: String,
    pub gradient_via: String,
    pub gradient_to: String,
    pub gradient_angle: u16,
    pub favorite_quote: String,
}

fn default_profile_page_theme() -> String {
    "app".to_string()
}

impl Default for LocalProfile {
    fn default() -> Self {
        Self {
            look: None,
            nickname: "Киноман".to_string(),
            bio: "Смотрю фильмы и сериалы в SerialRust без рекламы.".to_string(),
            avatar_url: String::new(),
            banner_url: String::new(),
            style_mode: "gradient".to_string(),
            page_theme_mode: "app".to_string(),
            accent_color: "#18181b".to_string(),
            gradient_from: "#18181b".to_string(),
            gradient_via: "#3f3f46".to_string(),
            gradient_to: "#71717a".to_string(),
            gradient_angle: 135,
            favorite_quote: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CustomThemeConfig {
    pub bg_mode: String,
    pub bg_color: String,
    pub bg_gradient_from: String,
    pub bg_gradient_via: String,
    pub bg_gradient_to: String,
    pub bg_gradient_angle: u16,
    pub bg_image: String,
    pub bg_blur: u8,
    pub bg_dim: u8,
    pub accent_color: String,
    pub surface_color: String,
    pub text_mode: String,
}

impl Default for CustomThemeConfig {
    fn default() -> Self {
        Self {
            bg_mode: "gradient".to_string(),
            bg_color: "#111114".to_string(),
            bg_gradient_from: "#14131c".to_string(),
            bg_gradient_via: "#1e1b2e".to_string(),
            bg_gradient_to: "#121826".to_string(),
            bg_gradient_angle: 135,
            bg_image: String::new(),
            bg_blur: 6,
            bg_dim: 45,
            accent_color: "#e4e4e7".to_string(),
            surface_color: "#1c1c22".to_string(),
            text_mode: "dark".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LiquidGlassConfig {
    pub enabled: bool,
    pub blur_px: u8,
    pub opacity: u8,
    pub border_glow: u8,
    pub saturation: u16,
    pub radius_px: u8,
}

impl Default for LiquidGlassConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            blur_px: 20,
            opacity: 58,
            border_glow: 45,
            saturation: 155,
            radius_px: 24,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedThemePreset {
    pub id: String,
    pub name: String,
    pub theme: String,
    pub custom_theme: CustomThemeConfig,
    pub liquid_glass: LiquidGlassConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    pub kodik_token: String,
    #[serde(default = "default_true")]
    pub kodik_auto_token: bool,
    #[serde(default)]
    pub yummy_id: String,
    pub api_port: u16,
    pub api_lan_enabled: bool,
    pub theme: String,
    pub preferred_quality: String,
    pub marathon_mode: bool,
    pub marathon_countdown_sec: u32,
    pub auto_skip_opening: bool,
    pub default_nickname: String,
    pub liked_genres: Vec<String>,
    pub disliked_genres: Vec<String>,
    #[serde(default)]
    pub custom_theme: CustomThemeConfig,
    #[serde(default)]
    pub liquid_glass: LiquidGlassConfig,
    #[serde(default)]
    pub saved_themes: Vec<SavedThemePreset>,
}

fn default_true() -> bool {
    true
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            kodik_token: String::new(),
            kodik_auto_token: true,
            yummy_id: String::new(),
            api_port: 8787,
            api_lan_enabled: false,
            theme: "corbel-light".to_string(),
            preferred_quality: "1080".to_string(),
            marathon_mode: true,
            marathon_countdown_sec: 8,
            auto_skip_opening: false,
            default_nickname: "Киноман".to_string(),
            liked_genres: Vec::new(),
            disliked_genres: Vec::new(),
            custom_theme: CustomThemeConfig::default(),
            liquid_glass: LiquidGlassConfig::default(),
            saved_themes: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettingsPublic {
    pub kodik_token_configured: bool,
    pub kodik_token_masked: String,
    pub kodik_auto_token: bool,
    #[serde(default)]
    pub yummy_id: String,
    pub api_port: u16,
    pub api_lan_enabled: bool,
    pub theme: String,
    pub preferred_quality: String,
    pub marathon_mode: bool,
    pub marathon_countdown_sec: u32,
    pub auto_skip_opening: bool,
    pub default_nickname: String,
    pub liked_genres: Vec<String>,
    pub disliked_genres: Vec<String>,
    pub custom_theme: CustomThemeConfig,
    pub liquid_glass: LiquidGlassConfig,
    #[serde(default)]
    pub saved_themes: Vec<SavedThemePreset>,
}

impl From<&AppSettings> for AppSettingsPublic {
    fn from(s: &AppSettings) -> Self {
        let masked = if s.kodik_token.len() > 8 {
            format!(
                "{}...{}",
                &s.kodik_token[..4],
                &s.kodik_token[s.kodik_token.len() - 4..]
            )
        } else if !s.kodik_token.is_empty() {
            "••••••••".to_string()
        } else {
            String::new()
        };
        Self {
            kodik_token_configured: !s.kodik_token.trim().is_empty(),
            kodik_token_masked: masked,
            kodik_auto_token: s.kodik_auto_token,
            yummy_id: s.yummy_id.clone(),
            api_port: s.api_port,
            api_lan_enabled: s.api_lan_enabled,
            theme: s.theme.clone(),
            preferred_quality: s.preferred_quality.clone(),
            marathon_mode: s.marathon_mode,
            marathon_countdown_sec: s.marathon_countdown_sec,
            auto_skip_opening: s.auto_skip_opening,
            default_nickname: s.default_nickname.clone(),
            liked_genres: s.liked_genres.clone(),
            disliked_genres: s.disliked_genres.clone(),
            custom_theme: s.custom_theme.clone(),
            liquid_glass: s.liquid_glass.clone(),
            saved_themes: s.saved_themes.clone(),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct UpdateSettingsRequest {
    pub kodik_token: Option<String>,
    pub clear_kodik_token: Option<bool>,
    pub kodik_auto_token: Option<bool>,
    pub yummy_id: Option<String>,
    pub api_port: Option<u16>,
    pub api_lan_enabled: Option<bool>,
    pub theme: Option<String>,
    pub preferred_quality: Option<String>,
    pub marathon_mode: Option<bool>,
    pub marathon_countdown_sec: Option<u32>,
    pub auto_skip_opening: Option<bool>,
    pub default_nickname: Option<String>,
    pub liked_genres: Option<Vec<String>>,
    pub disliked_genres: Option<Vec<String>>,
    pub custom_theme: Option<CustomThemeConfig>,
    pub liquid_glass: Option<LiquidGlassConfig>,
    pub saved_themes: Option<Vec<SavedThemePreset>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupBundle {
    #[serde(default)]
    pub goals: serde_json::Value,
    #[serde(default)]
    pub hunter: crate::hunter::Journal,
    #[serde(default)]
    pub episode_scores: std::collections::BTreeMap<String, u8>,
    pub version: u32,
    pub exported_at: String,
    #[serde(default)]
    pub profile: LocalProfile,
    pub library: Vec<LibraryEntry>,
    pub history: Vec<WatchHistoryEntry>,
    pub collections: Vec<Collection>,
    pub tierlists: Vec<TierList>,
    pub stats: AppStats,
    pub settings: AppSettingsPublic,
}
