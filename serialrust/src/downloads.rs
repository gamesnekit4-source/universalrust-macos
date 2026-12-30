use std::{
    collections::HashMap,
    path::PathBuf,
    process::Command,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, OnceLock,
    },
};

use axum::{
    extract::{Path, State},
    http::HeaderMap,
    Json,
};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::io::AsyncWriteExt;
use url::Url;
use uuid::Uuid;

use crate::{
    api::{check_snapshot, validate_public_url, AppState},
    error::{AppError, AppResult},
};

#[derive(Clone, Serialize)]
pub struct DownloadInfo {
    id: String,
    title: String,
    episode: f64,
    voice: String,
    quality: String,
    folder: String,
    file: String,
    status: String,
    progress: u8,
    bytes: u64,
    error: Option<String>,
    #[serde(skip)]
    cancel: Arc<AtomicBool>,
}

#[derive(Deserialize)]
pub struct StartRequest {
    title: String,
    episode: f64,
    voice: String,
    quality: String,
    source: String,
}

static FOLDER: OnceLock<Mutex<Option<PathBuf>>> = OnceLock::new();
static JOBS: OnceLock<Mutex<HashMap<String, DownloadInfo>>> = OnceLock::new();
fn folder() -> &'static Mutex<Option<PathBuf>> {
    FOLDER.get_or_init(|| Mutex::new(None))
}
fn jobs() -> &'static Mutex<HashMap<String, DownloadInfo>> {
    JOBS.get_or_init(|| Mutex::new(HashMap::new()))
}
fn update(id: &str, f: impl FnOnce(&mut DownloadInfo)) {
    if let Some(job) = jobs().lock().unwrap().get_mut(id) {
        f(job);
    }
}

pub async fn pick_folder(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> AppResult<Json<Value>> {
    check_snapshot(&headers, state.api_port)?;
    let result = tokio::task::spawn_blocking(|| {
        #[cfg(target_os = "windows")]
        {
            Command::new("powershell.exe")
                .args([
                    "-NoProfile",
                    "-STA",
                    "-WindowStyle",
                    "Hidden",
                    "-Command",
                    "[Console]::OutputEncoding=[System.Text.Encoding]::UTF8; Add-Type -AssemblyName System.Windows.Forms; $d=New-Object System.Windows.Forms.FolderBrowserDialog; $d.Description='Куда сохранить видео?'; if($d.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK){[Console]::Write($d.SelectedPath)}",
                ])
                .output()
        }
        #[cfg(target_os = "macos")]
        {
            Command::new("osascript")
                .args([
                    "-e",
                    "try\nPOSIX path of (choose folder with prompt \"Куда сохранить видео?\")\non error number -128\nreturn \"\"\nend try",
                ])
                .output()
        }
        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        {
            Err(std::io::Error::other("unsupported platform"))
        }
    })
    .await
    .map_err(|e| AppError::Internal(e.to_string()))?
    .map_err(|e| AppError::Internal(e.to_string()))?;
    if !result.status.success() {
        return Err(AppError::Internal("Не удалось открыть выбор папки".into()));
    }
    let path = String::from_utf8_lossy(&result.stdout).trim().to_string();
    if path.is_empty() {
        return Ok(Json(json!({"cancelled":true})));
    }
    let path = PathBuf::from(path);
    if !path.is_dir() {
        return Err(AppError::BadRequest("Папка не найдена".into()));
    }
    *folder().lock().unwrap() = Some(path.clone());
    Ok(Json(json!({"folder":path.to_string_lossy()})))
}

pub async fn list(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> AppResult<Json<Vec<DownloadInfo>>> {
    check_snapshot(&headers, state.api_port)?;
    let mut list: Vec<_> = jobs().lock().unwrap().values().cloned().collect();
    list.sort_by(|a, b| b.id.cmp(&a.id));
    Ok(Json(list))
}

fn clean_name(raw: &str) -> String {
    let value: String = raw
        .chars()
        .filter(|c| !c.is_control() && !"\\/:*?\"<>|".contains(*c))
        .take(100)
        .collect();
    if value.trim().is_empty() {
        "Видео".into()
    } else {
        value.trim().to_string()
    }
}

pub async fn start(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<StartRequest>,
) -> AppResult<Json<DownloadInfo>> {
    check_snapshot(&headers, state.api_port)?;
    let source = validate_public_url(&req.source)
        .ok_or_else(|| AppError::BadRequest("Некорректная ссылка на видео".into()))?;
    let dir = folder()
        .lock()
        .unwrap()
        .clone()
        .ok_or_else(|| AppError::BadRequest("Сначала выберите папку".into()))?;
    if !dir.is_dir() {
        return Err(AppError::BadRequest("Папка больше недоступна".into()));
    }
    let hls = source.path().to_ascii_lowercase().ends_with(".m3u8")
        || req.source.contains("/playlist");
    let id = Uuid::new_v4().to_string();
    let filename = format!(
        "{} - серия {} - {} - {}.{}",
        clean_name(&req.title),
        req.episode,
        clean_name(&req.voice),
        clean_name(&req.quality),
        if hls { "ts" } else { "mp4" }
    );
    let path = if dir.join(&filename).exists() {
        dir.join(format!(
            "{}-{}.{}",
            clean_name(&req.title),
            &id[..8],
            if hls { "ts" } else { "mp4" }
        ))
    } else {
        dir.join(filename)
    };
    let job = DownloadInfo {
        id: id.clone(),
        title: req.title,
        episode: req.episode,
        voice: req.voice,
        quality: req.quality,
        folder: dir.to_string_lossy().to_string(),
        file: path.file_name().unwrap().to_string_lossy().to_string(),
        status: "active".into(),
        progress: 0,
        bytes: 0,
        error: None,
        cancel: Arc::new(AtomicBool::new(false)),
    };
    jobs().lock().unwrap().insert(id.clone(), job.clone());
    let client = state.providers.http.clone();
    let cancel = job.cancel.clone();
    tokio::spawn(async move {
        let result = download(&client, &source, &path, hls, &id, &cancel).await;
        match result {
            Ok(()) => update(&id, |j| {
                j.status = "done".into();
                j.progress = 100
            }),
            Err(error) => {
                let _ = tokio::fs::remove_file(&path).await;
                update(&id, |j| {
                    j.status = if cancel.load(Ordering::Relaxed) {
                        "stopped"
                    } else {
                        "error"
                    }
                    .into();
                    j.error = Some(error)
                });
            }
        }
    });
    Ok(Json(job))
}

async fn playlist(
    client: &reqwest::Client,
    source: &Url,
    depth: u8,
) -> Result<(Url, Vec<Url>), String> {
    if depth > 3 {
        return Err("Слишком много вложенных плейлистов".into());
    }
    let response = client
        .get(source.clone())
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !response.status().is_success() {
        return Err(format!("Плейлист вернул HTTP {}", response.status()));
    }
    let base = response.url().clone();
    let body = response.text().await.map_err(|e| e.to_string())?;
    if body
        .lines()
        .any(|l| l.starts_with("#EXT-X-KEY") && !l.contains("METHOD=NONE"))
    {
        return Err("Защищённый поток нельзя сохранить".into());
    }
    if body.contains("#EXT-X-MAP") {
        return Err("Этот формат HLS пока не поддерживается".into());
    }
    let lines: Vec<&str> = body
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if lines.iter().any(|l| l.starts_with("#EXT-X-STREAM-INF")) {
        let child = lines
            .iter()
            .position(|l| l.starts_with("#EXT-X-STREAM-INF"))
            .and_then(|i| lines.iter().skip(i + 1).find(|l| !l.starts_with('#')))
            .ok_or("Нет видеодорожки")?;
        let next = base.join(child).map_err(|e| e.to_string())?;
        return Box::pin(playlist(client, &next, depth + 1)).await;
    }
    if !lines.iter().any(|l| *l == "#EXT-X-ENDLIST") {
        return Err("Прямой эфир нельзя сохранить".into());
    }
    let segments = lines
        .into_iter()
        .filter(|l| !l.starts_with('#'))
        .map(|l| base.join(l).map_err(|e| e.to_string()))
        .collect::<Result<Vec<_>, _>>()?;
    if segments.is_empty() {
        return Err("В потоке нет сегментов".into());
    }
    Ok((base, segments))
}

async fn download(
    client: &reqwest::Client,
    source: &Url,
    path: &PathBuf,
    hls: bool,
    id: &str,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let mut file = tokio::fs::File::create(path)
        .await
        .map_err(|e| format!("Не удалось создать файл: {e}"))?;
    let urls = if hls {
        playlist(client, source, 0).await?.1
    } else {
        vec![source.clone()]
    };
    let count = urls.len();
    for (index, url) in urls.into_iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return Err("Загрузка остановлена".into());
        }
        if validate_public_url(url.as_str()).is_none() {
            return Err("Некорректный адрес сегмента".into());
        }
        let response = client.get(url).send().await.map_err(|e| e.to_string())?;
        if !response.status().is_success() {
            return Err(format!("Источник вернул HTTP {}", response.status()));
        }
        let length = response.content_length().unwrap_or(0);
        let mut received = 0u64;
        let mut stream = response.bytes_stream();
        while let Some(part) = stream.next().await {
            if cancel.load(Ordering::Relaxed) {
                return Err("Загрузка остановлена".into());
            }
            let bytes = part.map_err(|e| e.to_string())?;
            file.write_all(&bytes)
                .await
                .map_err(|e| format!("Ошибка записи: {e}"))?;
            received += bytes.len() as u64;
            update(id, |j| {
                j.bytes += bytes.len() as u64;
                if length > 0 {
                    j.progress = (((index as f64 + received as f64 / length as f64)
                        / count as f64)
                        * 99.0) as u8;
                }
            });
        }
        update(id, |j| {
            j.progress = (((index + 1) as f64 / count as f64) * 99.0) as u8
        });
    }
    file.flush().await.map_err(|e| e.to_string())?;
    Ok(())
}

pub async fn stop(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    check_snapshot(&headers, state.api_port)?;
    if let Some(j) = jobs().lock().unwrap().get(&id) {
        j.cancel.store(true, Ordering::Relaxed);
    }
    Ok(Json(json!(true)))
}

pub async fn open_file(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    check_snapshot(&headers, state.api_port)?;
    let job = jobs()
        .lock()
        .unwrap()
        .get(&id)
        .cloned()
        .ok_or_else(|| AppError::NotFound("Загрузка не найдена".into()))?;
    if job.status != "done" {
        return Err(AppError::BadRequest("Загрузка ещё не завершена".into()));
    }
    let path = PathBuf::from(job.folder).join(job.file);
    if !path.is_file() {
        return Err(AppError::NotFound("Файл не найден".into()));
    }
    #[cfg(target_os = "windows")]
    Command::new("rundll32.exe")
        .arg("url.dll,FileProtocolHandler")
        .arg(path)
        .spawn()
        .map_err(|e| AppError::Internal(e.to_string()))?;
    #[cfg(target_os = "macos")]
    Command::new("open")
        .arg(path)
        .spawn()
        .map_err(|e| AppError::Internal(e.to_string()))?;
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    Command::new("xdg-open")
        .arg(path)
        .spawn()
        .map_err(|e| AppError::Internal(e.to_string()))?;
    Ok(Json(json!(true)))
}
