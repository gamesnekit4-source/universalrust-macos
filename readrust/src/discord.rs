use serde_json::{json, Value};
use std::io::{Error, Result};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    sync::watch,
    time::{timeout, Duration},
};

#[cfg(target_os = "windows")]
type DiscordPipe = tokio::net::windows::named_pipe::NamedPipeClient;
#[cfg(unix)]
type DiscordPipe = tokio::net::UnixStream;

async fn frame(pipe: &mut DiscordPipe, op: u32, data: &[u8]) -> Result<()> {
    let mut packet = Vec::with_capacity(8 + data.len());
    packet.extend_from_slice(&op.to_le_bytes());
    packet.extend_from_slice(&(data.len() as u32).to_le_bytes());
    packet.extend_from_slice(data);
    pipe.write_all(&packet).await
}

async fn response(pipe: &mut DiscordPipe) -> Result<Value> {
    loop {
        let op = pipe.read_u32_le().await?;
        let size = pipe.read_u32_le().await? as usize;
        if size > 1_048_576 || op == 2 {
            return Err(Error::other("closed"));
        }
        let mut buf = vec![0; size];
        pipe.read_exact(&mut buf).await?;
        if op == 3 {
            frame(pipe, 4, &buf).await?;
            continue;
        }
        if op == 1 {
            return Ok(serde_json::from_slice(&buf)?);
        }
    }
}

#[cfg(target_os = "windows")]
async fn connect(id: &str) -> Result<DiscordPipe> {
    use tokio::net::windows::named_pipe::ClientOptions;
    for n in 0..10 {
        if let Ok(mut pipe) = ClientOptions::new().open(format!(r"\\.\pipe\discord-ipc-{n}")) {
            frame(
                &mut pipe,
                0,
                json!({"v":1,"client_id":id}).to_string().as_bytes(),
            )
            .await?;
            if response(&mut pipe).await?["evt"] == "READY" {
                return Ok(pipe);
            }
        }
    }
    Err(Error::other("Discord unavailable"))
}

#[cfg(unix)]
async fn connect(id: &str) -> Result<DiscordPipe> {
    let mut roots: Vec<String> = Vec::new();
    for var in ["XDG_RUNTIME_DIR", "TMPDIR", "TMP", "TEMP"] {
        if let Ok(v) = std::env::var(var) {
            if !v.trim().is_empty() {
                roots.push(v.trim_end_matches('/').to_string());
            }
        }
    }
    roots.push("/tmp".to_string());
    for root in roots {
        for n in 0..10 {
            let sock = format!("{root}/discord-ipc-{n}");
            if let Ok(mut pipe) = tokio::net::UnixStream::connect(&sock).await {
                frame(
                    &mut pipe,
                    0,
                    json!({"v":1,"client_id":id}).to_string().as_bytes(),
                )
                .await?;
                if response(&mut pipe).await?["evt"] == "READY" {
                    return Ok(pipe);
                }
            }
        }
    }
    Err(Error::other("Discord unavailable"))
}

pub fn start() -> watch::Sender<Value> {
    let (tx, mut rx) = watch::channel(Value::Null);
    std::thread::spawn(move || {
        let Ok(rt) = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        else {
            return;
        };
        rt.block_on(async move {
            let mut pipe = None;
            let mut last_id = String::new();
            while rx.changed().await.is_ok() {
                let msg = rx.borrow_and_update().clone();
                let id = msg["id"].as_str().unwrap_or_default();
                if last_id != id {
                    pipe = None;
                    last_id = id.to_owned();
                }
                if id.is_empty() {
                    continue;
                }
                let result = timeout(Duration::from_secs(5), async {
                    if pipe.is_none() {
                        pipe = Some(connect(id).await?);
                    }
                    let client = pipe.as_mut().unwrap();
                    let command = json!({"cmd":"SET_ACTIVITY","nonce":uuid::Uuid::new_v4().to_string(),
                        "args":{"pid":std::process::id(),"activity":msg["activity"]}});
                    frame(client, 1, command.to_string().as_bytes()).await?;
                    if response(client).await?["evt"] == "ERROR" {
                        return Err(Error::other("activity rejected"));
                    }
                    Ok::<(), Error>(())
                })
                .await;
                if !matches!(result, Ok(Ok(()))) {
                    pipe = None;
                }
            }
        })
    });
    tx
}

pub fn setup<'a>(
    builder: wry::WebViewBuilder<'a>,
    tx: watch::Sender<Value>,
    port: u16,
    proxy: tao::event_loop::EventLoopProxy<crate::UserEvent>,
) -> wry::WebViewBuilder<'a> {
    let (startup, hide) = crate::system_options();
    builder
        .with_initialization_script(&format!(
            "window.windowsOptions={{startup:{startup},hide:{hide}}}"
        ))
        .with_initialization_script_for_main_only(include_str!("bridge.js"), false)
        .with_ipc_handler(move |req| {
            if req.uri().host() != Some("127.0.0.1")
                || req.uri().port_u16() != Some(port)
                || req.body().len() > 4096
            {
                return;
            }
            if let Ok(msg) = serde_json::from_str::<Value>(req.body()) {
                if msg["kind"] == "windows" {
                    if let (Some(key), Some(value)) = (msg["key"].as_str(), msg["value"].as_bool())
                    {
                        if matches!(key, "startup" | "hide") {
                            let _ = proxy.send_event(crate::UserEvent::SystemSetting(
                                key.into(),
                                value,
                            ));
                        }
                    }
                }
                if msg["kind"] == "presence" {
                    let _ = tx.send(msg);
                }
            }
        })
}
