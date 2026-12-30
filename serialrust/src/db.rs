use std::path::PathBuf;
use std::sync::Arc;

use chrono::Utc;
use redb::{Database, ReadableTable, TableDefinition};

use crate::error::{AppError, AppResult};
use crate::models::{
    AppSettings, AppSettingsPublic, AppStats, BackupBundle, Collection, LibraryEntry, LocalProfile,
    TierList, WatchHistoryEntry,
};

static GOAL_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

const KV_TABLE: TableDefinition<&str, &str> = TableDefinition::new("kv");
const CACHE_TABLE: TableDefinition<&str, &str> = TableDefinition::new("cache");
const LIBRARY_TABLE: TableDefinition<&str, &str> = TableDefinition::new("library");
const HISTORY_TABLE: TableDefinition<&str, &str> = TableDefinition::new("history");
const COLLECTIONS_TABLE: TableDefinition<&str, &str> = TableDefinition::new("collections");
const TIERLISTS_TABLE: TableDefinition<&str, &str> = TableDefinition::new("tierlists");

#[derive(serde::Serialize, serde::Deserialize)]
struct CacheEntry {
    expires_at: i64,
    payload: String,
}

#[derive(Clone)]
pub struct LocalDb {
    db: Arc<Database>,
    pub path: PathBuf,
}

impl LocalDb {
    pub fn open() -> AppResult<Self> {
        let data_dir = Self::resolve_data_dir()?;
        std::fs::create_dir_all(&data_dir)
            .map_err(|e| AppError::Database(format!("Не удалось создать папку данных: {e}")))?;

        let db_path = data_dir.join("serialrust.redb");
        let db = Database::create(&db_path)
            .map_err(|e| AppError::Database(format!("Не удалось открыть БД: {e}")))?;

        let write_txn = db
            .begin_write()
            .map_err(|e| AppError::Database(e.to_string()))?;
        {
            let _ = write_txn.open_table(KV_TABLE);
            let _ = write_txn.open_table(CACHE_TABLE);
            let _ = write_txn.open_table(LIBRARY_TABLE);
            let _ = write_txn.open_table(HISTORY_TABLE);
            let _ = write_txn.open_table(COLLECTIONS_TABLE);
            let _ = write_txn.open_table(TIERLISTS_TABLE);
        }
        write_txn
            .commit()
            .map_err(|e| AppError::Database(e.to_string()))?;

        let instance = Self {
            db: Arc::new(db),
            path: db_path,
        };

        if instance.get_kv("seeded_v2")?.is_none() {
            let now = Utc::now().to_rfc3339();
            let starters = vec![
                Collection {
                    id: "starter-weekend".to_string(),
                    name: "На вечер и выходные".to_string(),
                    description: "Фильмы и сериалы для уютного просмотра".to_string(),
                    color: "#18181b".to_string(),
                    items: vec![],
                    created_at: now.clone(),
                    updated_at: now.clone(),
                },
                Collection {
                    id: "starter-masterpieces".to_string(),
                    name: "Шедевры кино 10/10".to_string(),
                    description: "То, что хочется пересматривать снова".to_string(),
                    color: "#059669".to_string(),
                    items: vec![],
                    created_at: now.clone(),
                    updated_at: now,
                },
            ];
            for c in starters {
                let _ = instance.save_collection(&c);
            }
            let _ = instance.set_kv("seeded_v2", "1");
        }

        Ok(instance)
    }

    fn resolve_data_dir() -> AppResult<PathBuf> {
        #[cfg(target_os = "macos")]
        {
            if let Ok(home) = std::env::var("HOME") {
                let candidate = PathBuf::from(home)
                    .join("Library")
                    .join("Application Support")
                    .join("SerialRust");
                if std::fs::create_dir_all(&candidate).is_ok() {
                    return Ok(candidate);
                }
            }
        }
        #[cfg(not(target_os = "macos"))]
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                let candidate = dir.join("serialrust_data");
                if std::fs::create_dir_all(&candidate).is_ok() {
                    return Ok(candidate);
                }
            }
        }
        if let Ok(local_app) = std::env::var("LOCALAPPDATA") {
            return Ok(PathBuf::from(local_app).join("SerialRust"));
        }
        Ok(PathBuf::from("./serialrust_data"))
    }

    fn get_kv(&self, key: &str) -> AppResult<Option<String>> {
        let read_txn = self
            .db
            .begin_read()
            .map_err(|e| AppError::Database(e.to_string()))?;
        let table = read_txn
            .open_table(KV_TABLE)
            .map_err(|e| AppError::Database(e.to_string()))?;
        let val = table
            .get(key)
            .map_err(|e| AppError::Database(e.to_string()))?
            .map(|g| g.value().to_string());
        Ok(val)
    }

    fn set_kv(&self, key: &str, value: &str) -> AppResult<()> {
        let write_txn = self
            .db
            .begin_write()
            .map_err(|e| AppError::Database(e.to_string()))?;
        {
            let mut table = write_txn
                .open_table(KV_TABLE)
                .map_err(|e| AppError::Database(e.to_string()))?;
            table
                .insert(key, value)
                .map_err(|e| AppError::Database(e.to_string()))?;
        }
        write_txn
            .commit()
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(())
    }

    pub fn get_profile(&self) -> AppResult<LocalProfile> {
        match self.get_kv("profile")? {
            Some(raw) => Ok(serde_json::from_str(&raw).unwrap_or_default()),
            None => Ok(LocalProfile::default()),
        }
    }

    pub fn save_profile(&self, profile: &LocalProfile) -> AppResult<()> {
        let raw = serde_json::to_string(profile)?;
        self.set_kv("profile", &raw)
    }

    pub fn get_settings(&self) -> AppResult<AppSettings> {
        match self.get_kv("settings")? {
            Some(raw) => Ok(serde_json::from_str(&raw).unwrap_or_default()),
            None => Ok(AppSettings::default()),
        }
    }

    pub fn save_settings(&self, settings: &AppSettings) -> AppResult<()> {
        let raw = serde_json::to_string(settings)?;
        self.set_kv("settings", &raw)
    }

    pub fn get_stats(&self) -> AppResult<AppStats> {
        match self.get_kv("stats")? {
            Some(raw) => Ok(serde_json::from_str(&raw).unwrap_or_default()),
            None => Ok(AppStats::default()),
        }
    }

    pub fn save_stats(&self, stats: &AppStats) -> AppResult<()> {
        let raw = serde_json::to_string(stats)?;
        self.set_kv("stats", &raw)
    }

    pub fn get_cache<T: serde::de::DeserializeOwned>(&self, key: &str) -> Option<T> {
        let read_txn = self.db.begin_read().ok()?;
        let table = read_txn.open_table(CACHE_TABLE).ok()?;
        let raw = table.get(key).ok()??.value().to_string();
        let entry: CacheEntry = serde_json::from_str(&raw).ok()?;
        if entry.expires_at < Utc::now().timestamp() {
            return None;
        }
        serde_json::from_str(&entry.payload).ok()
    }

    pub fn set_cache<T: serde::Serialize>(&self, key: &str, value: &T, ttl_secs: i64) {
        let Ok(payload) = serde_json::to_string(value) else {
            return;
        };
        let entry = CacheEntry {
            expires_at: Utc::now().timestamp() + ttl_secs,
            payload,
        };
        let Ok(raw) = serde_json::to_string(&entry) else {
            return;
        };
        if let Ok(write_txn) = self.db.begin_write() {
            if let Ok(mut table) = write_txn.open_table(CACHE_TABLE) {
                let _ = table.insert(key, raw.as_str());
            }
            let _ = write_txn.commit();
        }
    }

    pub fn clear_cache(&self) -> AppResult<usize> {
        let write_txn = self
            .db
            .begin_write()
            .map_err(|e| AppError::Database(e.to_string()))?;
        let count;
        {
            let mut table = write_txn
                .open_table(CACHE_TABLE)
                .map_err(|e| AppError::Database(e.to_string()))?;
            let keys: Vec<String> = table
                .iter()
                .map_err(|e| AppError::Database(e.to_string()))?
                .filter_map(|item| item.ok().map(|(k, _)| k.value().to_string()))
                .collect();
            count = keys.len();
            for k in keys {
                let _ = table.remove(k.as_str());
            }
        }
        write_txn
            .commit()
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(count)
    }

    pub fn list_library(&self) -> AppResult<Vec<LibraryEntry>> {
        let read_txn = self
            .db
            .begin_read()
            .map_err(|e| AppError::Database(e.to_string()))?;
        let table = read_txn
            .open_table(LIBRARY_TABLE)
            .map_err(|e| AppError::Database(e.to_string()))?;
        let mut items: Vec<LibraryEntry> = table
            .iter()
            .map_err(|e| AppError::Database(e.to_string()))?
            .filter_map(|r| r.ok())
            .filter_map(|(_, v)| serde_json::from_str::<LibraryEntry>(v.value()).ok())
            .collect();
        items.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        Ok(items)
    }

    pub fn get_library_entry(&self, anime_id: &str) -> AppResult<Option<LibraryEntry>> {
        let read_txn = self
            .db
            .begin_read()
            .map_err(|e| AppError::Database(e.to_string()))?;
        let table = read_txn
            .open_table(LIBRARY_TABLE)
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(table
            .get(anime_id)
            .map_err(|e| AppError::Database(e.to_string()))?
            .and_then(|g| serde_json::from_str(g.value()).ok()))
    }

    pub fn upsert_library(&self, entry: &LibraryEntry) -> AppResult<()> {
        let raw = serde_json::to_string(entry)?;
        let write_txn = self
            .db
            .begin_write()
            .map_err(|e| AppError::Database(e.to_string()))?;
        {
            let mut table = write_txn
                .open_table(LIBRARY_TABLE)
                .map_err(|e| AppError::Database(e.to_string()))?;
            table
                .insert(entry.anime_id.as_str(), raw.as_str())
                .map_err(|e| AppError::Database(e.to_string()))?;
        }
        write_txn
            .commit()
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(())
    }

    pub fn delete_library(&self, anime_id: &str) -> AppResult<()> {
        let write_txn = self
            .db
            .begin_write()
            .map_err(|e| AppError::Database(e.to_string()))?;
        {
            let mut table = write_txn
                .open_table(LIBRARY_TABLE)
                .map_err(|e| AppError::Database(e.to_string()))?;
            let _ = table.remove(anime_id);
        }
        write_txn
            .commit()
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(())
    }

    pub fn list_history(&self) -> AppResult<Vec<WatchHistoryEntry>> {
        let read_txn = self
            .db
            .begin_read()
            .map_err(|e| AppError::Database(e.to_string()))?;
        let table = read_txn
            .open_table(HISTORY_TABLE)
            .map_err(|e| AppError::Database(e.to_string()))?;
        let mut items: Vec<WatchHistoryEntry> = table
            .iter()
            .map_err(|e| AppError::Database(e.to_string()))?
            .filter_map(|r| r.ok())
            .filter_map(|(_, v)| serde_json::from_str::<WatchHistoryEntry>(v.value()).ok())
            .collect();
        items.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        Ok(items)
    }

    pub fn get_history_entry(&self, anime_id: &str) -> AppResult<Option<WatchHistoryEntry>> {
        let read_txn = self
            .db
            .begin_read()
            .map_err(|e| AppError::Database(e.to_string()))?;
        let table = read_txn
            .open_table(HISTORY_TABLE)
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(table
            .get(anime_id)
            .map_err(|e| AppError::Database(e.to_string()))?
            .and_then(|g| serde_json::from_str(g.value()).ok()))
    }

    pub fn upsert_history(&self, entry: &WatchHistoryEntry) -> AppResult<()> {
        let raw = serde_json::to_string(entry)?;
        let write_txn = self
            .db
            .begin_write()
            .map_err(|e| AppError::Database(e.to_string()))?;
        {
            let mut table = write_txn
                .open_table(HISTORY_TABLE)
                .map_err(|e| AppError::Database(e.to_string()))?;
            table
                .insert(entry.anime_id.as_str(), raw.as_str())
                .map_err(|e| AppError::Database(e.to_string()))?;
        }
        write_txn
            .commit()
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(())
    }

    pub fn delete_history(&self, anime_id: &str) -> AppResult<()> {
        let write_txn = self
            .db
            .begin_write()
            .map_err(|e| AppError::Database(e.to_string()))?;
        {
            let mut table = write_txn
                .open_table(HISTORY_TABLE)
                .map_err(|e| AppError::Database(e.to_string()))?;
            let _ = table.remove(anime_id);
        }
        write_txn
            .commit()
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(())
    }

    pub fn list_collections(&self) -> AppResult<Vec<Collection>> {
        let read_txn = self
            .db
            .begin_read()
            .map_err(|e| AppError::Database(e.to_string()))?;
        let table = read_txn
            .open_table(COLLECTIONS_TABLE)
            .map_err(|e| AppError::Database(e.to_string()))?;
        let mut items: Vec<Collection> = table
            .iter()
            .map_err(|e| AppError::Database(e.to_string()))?
            .filter_map(|r| r.ok())
            .filter_map(|(_, v)| serde_json::from_str::<Collection>(v.value()).ok())
            .collect();
        items.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        Ok(items)
    }

    pub fn save_collection(&self, col: &Collection) -> AppResult<()> {
        let raw = serde_json::to_string(col)?;
        let write_txn = self
            .db
            .begin_write()
            .map_err(|e| AppError::Database(e.to_string()))?;
        {
            let mut table = write_txn
                .open_table(COLLECTIONS_TABLE)
                .map_err(|e| AppError::Database(e.to_string()))?;
            table
                .insert(col.id.as_str(), raw.as_str())
                .map_err(|e| AppError::Database(e.to_string()))?;
        }
        write_txn
            .commit()
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(())
    }

    pub fn delete_collection(&self, id: &str) -> AppResult<()> {
        let write_txn = self
            .db
            .begin_write()
            .map_err(|e| AppError::Database(e.to_string()))?;
        {
            let mut table = write_txn
                .open_table(COLLECTIONS_TABLE)
                .map_err(|e| AppError::Database(e.to_string()))?;
            let _ = table.remove(id);
        }
        write_txn
            .commit()
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(())
    }

    pub fn list_tierlists(&self) -> AppResult<Vec<TierList>> {
        let read_txn = self
            .db
            .begin_read()
            .map_err(|e| AppError::Database(e.to_string()))?;
        let table = read_txn
            .open_table(TIERLISTS_TABLE)
            .map_err(|e| AppError::Database(e.to_string()))?;
        let mut items: Vec<TierList> = table
            .iter()
            .map_err(|e| AppError::Database(e.to_string()))?
            .filter_map(|r| r.ok())
            .filter_map(|(_, v)| serde_json::from_str::<TierList>(v.value()).ok())
            .collect();
        items.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        Ok(items)
    }

    pub fn save_tierlist(&self, tl: &TierList) -> AppResult<()> {
        let raw = serde_json::to_string(tl)?;
        let write_txn = self
            .db
            .begin_write()
            .map_err(|e| AppError::Database(e.to_string()))?;
        {
            let mut table = write_txn
                .open_table(TIERLISTS_TABLE)
                .map_err(|e| AppError::Database(e.to_string()))?;
            table
                .insert(tl.id.as_str(), raw.as_str())
                .map_err(|e| AppError::Database(e.to_string()))?;
        }
        write_txn
            .commit()
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(())
    }

    pub fn delete_tierlist(&self, id: &str) -> AppResult<()> {
        let write_txn = self
            .db
            .begin_write()
            .map_err(|e| AppError::Database(e.to_string()))?;
        {
            let mut table = write_txn
                .open_table(TIERLISTS_TABLE)
                .map_err(|e| AppError::Database(e.to_string()))?;
            let _ = table.remove(id);
        }
        write_txn
            .commit()
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(())
    }

    pub fn export_backup(&self) -> AppResult<BackupBundle> {
        let settings = self.get_settings()?;
        Ok(BackupBundle {
            goals: serde_json::from_str(&self.get_kv("goals")?.unwrap_or_else(|| "null".into()))?,
            hunter: self.hunter()?,
            episode_scores: self.scores()?,
            version: 2,
            exported_at: Utc::now().to_rfc3339(),
            profile: self.get_profile()?,
            library: self.list_library()?,
            history: self.list_history()?,
            collections: self.list_collections()?,
            tierlists: self.list_tierlists()?,
            stats: self.get_stats()?,
            settings: AppSettingsPublic::from(&settings),
        })
    }

    pub fn hunter(&self) -> AppResult<crate::hunter::Journal> {
        Ok(match self.get_kv("hunter")? {
            Some(raw) => serde_json::from_str(&raw)?,
            None => Default::default(),
        })
    }

    pub fn track_hunter(&self, segment: crate::hunter::Segment) -> AppResult<serde_json::Value> {
        static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut book = self.hunter()?;
        let before = serde_json::to_string(&book)?;
        let fresh = book.record(segment);
        let after = serde_json::to_string(&book)?;
        if before != after {
            self.set_kv("hunter", &after)?;
        }
        Ok(serde_json::json!({"fresh": fresh, "changed": before != after}))
    }

    pub fn scores(&self) -> AppResult<std::collections::BTreeMap<String, u8>> {
        Ok(serde_json::from_str(
            &self.get_kv("episode_scores")?.unwrap_or_else(|| "{}".into()),
        )?)
    }

    pub fn set_score(&self, key: String, units: u8) -> AppResult<()> {
        static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut map = self.scores()?;
        if units == 0 {
            map.remove(&key);
        } else {
            map.insert(key, units);
        }
        self.set_kv("episode_scores", &serde_json::to_string(&map)?)
    }

    pub fn save_goals(&self, owner: &str, data: &serde_json::Value) -> AppResult<()> {
        let _guard = GOAL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        if self.cloud_owner()? != owner || !data.is_object() {
            return Err(AppError::BadRequest("Профиль изменился".into()));
        }
        self.set_kv("goals", &serde_json::to_string(data)?)
    }

    pub fn cloud_owner(&self) -> AppResult<String> {
        Ok(self.get_kv("sync_owner")?.unwrap_or_default())
    }

    pub fn switch_snapshot(&self, owner: &str, data: Option<BackupBundle>) -> AppResult<()> {
        let _guard = GOAL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let old = self.cloud_owner()?;
        let previous = self.export_backup()?;
        let mut next = if let Some(b) = data {
            b
        } else if let Some(raw) = self.get_kv(&format!("local_copy:{owner}"))? {
            serde_json::from_str(&raw)?
        } else if old.is_empty() {
            previous.clone()
        } else {
            BackupBundle {
                profile: Default::default(),
                stats: Default::default(),
                library: vec![],
                history: vec![],
                goals: Default::default(),
                hunter: Default::default(),
                episode_scores: Default::default(),
                collections: vec![],
                tierlists: vec![],
                ..previous.clone()
            }
        };
        next.settings = previous.settings.clone();
        let err = |e: String| AppError::Database(e);
        let tx = self.db.begin_write().map_err(|e| err(e.to_string()))?;
        {
            let mut kv = tx.open_table(KV_TABLE).map_err(|e| err(e.to_string()))?;
            for (key, value) in [
                (
                    format!("local_copy:{old}"),
                    serde_json::to_string(&previous)?,
                ),
                ("sync_owner".into(), owner.to_owned()),
                ("profile".into(), serde_json::to_string(&next.profile)?),
                ("stats".into(), serde_json::to_string(&next.stats)?),
                ("goals".into(), serde_json::to_string(&next.goals)?),
                ("hunter".into(), serde_json::to_string(&next.hunter)?),
                (
                    "episode_scores".into(),
                    serde_json::to_string(&next.episode_scores)?,
                ),
            ] {
                kv.insert(key.as_str(), value.as_str())
                    .map_err(|e| err(e.to_string()))?;
            }
        }
        macro_rules! replace_rows {
            ($table:expr, $items:expr, $id:ident) => {{
                let mut table = tx.open_table($table).map_err(|e| err(e.to_string()))?;
                table.retain(|_, _| false).map_err(|e| err(e.to_string()))?;
                for item in &$items {
                    let raw = serde_json::to_string(item)?;
                    table
                        .insert(item.$id.as_str(), raw.as_str())
                        .map_err(|e| err(e.to_string()))?;
                }
            }};
        }
        replace_rows!(LIBRARY_TABLE, next.library, anime_id);
        replace_rows!(HISTORY_TABLE, next.history, anime_id);
        replace_rows!(COLLECTIONS_TABLE, next.collections, id);
        replace_rows!(TIERLISTS_TABLE, next.tierlists, id);
        tx.commit().map_err(|e| err(e.to_string()))?;
        Ok(())
    }

    pub fn import_backup(&self, bundle: BackupBundle) -> AppResult<()> {
        self.save_profile(&bundle.profile)?;
        if bundle.goals.is_object() {
            self.set_kv("goals", &serde_json::to_string(&bundle.goals)?)?;
        }
        self.set_kv("hunter", &serde_json::to_string(&bundle.hunter)?)?;
        let mut scores = self.scores()?;
        scores.extend(bundle.episode_scores);
        self.set_kv("episode_scores", &serde_json::to_string(&scores)?)?;
        for item in &bundle.library {
            self.upsert_library(item)?;
        }
        for item in &bundle.history {
            self.upsert_history(item)?;
        }
        for col in &bundle.collections {
            self.save_collection(col)?;
        }
        for tl in &bundle.tierlists {
            self.save_tierlist(tl)?;
        }
        self.save_stats(&bundle.stats)?;

        let mut current = self.get_settings()?;
        current.theme = bundle.settings.theme;
        current.preferred_quality = bundle.settings.preferred_quality;
        current.yummy_id = bundle.settings.yummy_id.clone();
        current.marathon_mode = bundle.settings.marathon_mode;
        current.marathon_countdown_sec = bundle.settings.marathon_countdown_sec;
        current.auto_skip_opening = bundle.settings.auto_skip_opening;
        current.default_nickname = bundle.settings.default_nickname;
        current.liked_genres = bundle.settings.liked_genres;
        current.disliked_genres = bundle.settings.disliked_genres;
        current.custom_theme = bundle.settings.custom_theme;
        current.liquid_glass = bundle.settings.liquid_glass;
        self.save_settings(&current)?;

        Ok(())
    }
}
