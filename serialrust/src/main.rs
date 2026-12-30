#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod api;
mod db;
mod discord;
mod downloads;
mod error;
mod hunter;
mod models;
mod providers;
mod recommendations;
mod watch_party;

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;

use tao::{
    dpi::LogicalSize,
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder},
    window::{Fullscreen, Icon, Window, WindowBuilder, WindowId},
};
use tracing_subscriber::EnvFilter;
use wry::{WebView, WebViewBuilder};

use crate::api::{build_router, AppState};
use crate::db::LocalDb;
use crate::providers::ProviderHub;
use crate::watch_party::WatchPartyHub;

const APP_ICON_RGBA: &[u8] = include_bytes!("../assets/icon_64.rgba");

#[derive(Debug, Clone)]
pub enum UserEvent {
    OpenPopout {
        url: String,
        title: String,
        always_on_top: bool,
    },
    Restore,
    Quit,
    SystemSetting(String, bool),
    ToggleFullscreen {
        enabled: bool,
        target_popout: bool,
    },
    SetPopoutPin {
        pinned: bool,
    },
}

fn load_app_icon() -> Option<Icon> {
    Icon::from_rgba(APP_ICON_RGBA.to_vec(), 64, 64).ok()
}

fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let headless = std::env::args().any(|a| a == "--headless" || a == "--api-only");

    let db = match LocalDb::open() {
        Ok(d) => d,
        Err(e) => {
            eprintln!("Не удалось открыть локальную базу данных: {e}");
            return;
        }
    };

    let settings = db.get_settings().unwrap_or_default();
    let requested_port = std::env::var("SERIALRUST_PORT")
        .ok()
        .and_then(|v| v.parse::<u16>().ok())
        .unwrap_or(settings.api_port);
    let lan_enabled = settings.api_lan_enabled;

    let providers = match ProviderHub::new(db.clone()) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("Не удалось инициализировать HTTP-клиент: {e}");
            return;
        }
    };
    let party = WatchPartyHub::new();

    let gui_event_loop = if !headless {
        Some(EventLoopBuilder::<UserEvent>::with_user_event().build())
    } else {
        None
    };
    let window_tx = gui_event_loop.as_ref().map(|el| el.create_proxy());

    let (addr_tx, addr_rx) = std::sync::mpsc::channel::<Result<SocketAddr, String>>();

    let db_srv = db.clone();
    let providers_srv = providers.clone();
    let party_srv = party.clone();

    std::thread::spawn(move || {
        #[cfg(target_os = "macos")]
        let rt_res = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .max_blocking_threads(3)
            .thread_stack_size(512 * 1024)
            .enable_all()
            .build();
        #[cfg(not(target_os = "macos"))]
        let rt_res = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build();
        let rt = match rt_res {
            Ok(rt) => rt,
            Err(e) => {
                let _ = addr_tx.send(Err(format!("Tokio init error: {e}")));
                return;
            }
        };

        rt.block_on(async move {
            // Warm up Kodik auto-token; on macOS keep RAM minimal by loading pools on demand
            let p_warm = providers_srv.clone();
            tokio::spawn(async move {
                let _ = p_warm.resolve_kodik_token().await;
            });
            #[cfg(not(target_os = "macos"))]
            {
                let p_pools = providers_srv.clone();
                tokio::spawn(async move {
                    let _ = p_pools.get_prestige_series().await;
                    let _ = p_pools.get_prestige_movies().await;
                    let _ = p_pools.schedule_season().await;
                });
            }

            let host = if lan_enabled { "0.0.0.0" } else { "127.0.0.1" };
            let primary_bind = format!("{host}:{requested_port}");

            // Bind primary port (8787 for zero-config Discord OAuth compatibility with AniRust),
            // cleanly falling back to 8788 / OS port if AniRust.exe is open simultaneously!
            let listener = match tokio::net::TcpListener::bind(&primary_bind).await {
                Ok(l) => l,
                Err(_) => match tokio::net::TcpListener::bind(format!("{host}:8788")).await {
                    Ok(l) => l,
                    Err(_) => match tokio::net::TcpListener::bind(format!("{host}:0")).await {
                        Ok(l) => l,
                        Err(e) => {
                            let _ = addr_tx.send(Err(format!("Bind failed: {e}")));
                            return;
                        }
                    },
                },
            };

            let local_addr = match listener.local_addr() {
                Ok(a) => a,
                Err(e) => {
                    let _ = addr_tx.send(Err(format!("local_addr error: {e}")));
                    return;
                }
            };

            let state = Arc::new(AppState {
                db: db_srv,
                providers: providers_srv,
                party: party_srv,
                api_port: local_addr.port(),
                lan_enabled,
                window_tx,
            });

            let router = build_router(state);
            let _ = addr_tx.send(Ok(local_addr));

            if let Err(e) = axum::serve(listener, router).await {
                tracing::error!("Axum server error: {e}");
            }
        });
    });

    let bound_addr = match addr_rx.recv() {
        Ok(Ok(a)) => a,
        Ok(Err(e)) => {
            eprintln!("Ошибка запуска API-сервера: {e}");
            return;
        }
        Err(e) => {
            eprintln!("Поток сервера завершился: {e}");
            return;
        }
    };

    let app_url = format!("http://127.0.0.1:{}/", bound_addr.port());
    tracing::info!("SerialRust API & UI запущены на {app_url}");

    let Some(event_loop) = gui_event_loop else {
        println!("SerialRust running in headless API mode at {app_url}");
        loop {
            std::thread::sleep(std::time::Duration::from_secs(3600));
        }
    };

    let icon = load_app_icon();

    let mut win_builder = WindowBuilder::new()
        .with_title("SerialRust")
        .with_inner_size(LogicalSize::new(1400.0, 880.0))
        .with_min_inner_size(LogicalSize::new(960.0, 620.0));
    if let Some(ic) = icon.clone() {
        win_builder = win_builder.with_window_icon(Some(ic));
    }

    let main_window = match win_builder.build(&event_loop) {
        Ok(w) => w,
        Err(e) => {
            eprintln!("Не удалось создать окно приложения: {e}");
            return;
        }
    };
    let main_window_id: WindowId = main_window.id();

    #[cfg(target_os = "macos")]
    let _mac_menu = {
        use tray_icon::menu::{Menu, PredefinedMenuItem, Submenu};
        let menu = Menu::new();
        let app_sub = Submenu::new("SerialRust", true);
        let _ = app_sub.append_items(&[
            &PredefinedMenuItem::about(None, None),
            &PredefinedMenuItem::separator(),
            &PredefinedMenuItem::hide(None),
            &PredefinedMenuItem::hide_others(None),
            &PredefinedMenuItem::show_all(None),
            &PredefinedMenuItem::separator(),
            &PredefinedMenuItem::quit(None),
        ]);
        let edit_sub = Submenu::new("Правка", true);
        let _ = edit_sub.append_items(&[
            &PredefinedMenuItem::undo(None),
            &PredefinedMenuItem::redo(None),
            &PredefinedMenuItem::separator(),
            &PredefinedMenuItem::cut(None),
            &PredefinedMenuItem::copy(None),
            &PredefinedMenuItem::paste(None),
            &PredefinedMenuItem::select_all(None),
        ]);
        let win_sub = Submenu::new("Окно", true);
        let _ = win_sub.append_items(&[
            &PredefinedMenuItem::minimize(None),
            &PredefinedMenuItem::close_window(None),
        ]);
        let _ = menu.append_items(&[&app_sub, &edit_sub, &win_sub]);
        menu.init_for_nsapp();
        menu
    };

    let tray_proxy = event_loop.create_proxy();
    let menu_proxy = tray_proxy.clone();
    let tray_menu = tray_icon::menu::Menu::new();
    let show = tray_icon::menu::MenuItem::new("Открыть SerialRust", true, None);
    let quit = tray_icon::menu::MenuItem::new("Выход", true, None);
    let _ = tray_menu.append_items(&[&show, &quit]);
    let quit_id = quit.id().clone();
    tray_icon::menu::MenuEvent::set_event_handler(Some(move |e: tray_icon::menu::MenuEvent| {
        let _ = menu_proxy.send_event(if e.id == quit_id {
            UserEvent::Quit
        } else {
            UserEvent::Restore
        });
    }));
    tray_icon::TrayIconEvent::set_event_handler(Some(move |e: tray_icon::TrayIconEvent| {
        if matches!(
            e,
            tray_icon::TrayIconEvent::Click {
                button: tray_icon::MouseButton::Left,
                button_state: tray_icon::MouseButtonState::Up,
                ..
            }
        ) {
            let _ = tray_proxy.send_event(UserEvent::Restore);
        }
    }));
    let mut tray = None;
    let mut hide = system_options().1;
    let presence = discord::start();
    let allow_popup = |url: String| -> bool {
        let low = url.to_lowercase();
        low.starts_with("http://127.0.0.1")
            || low.starts_with("http://localhost")
            || low.contains("discord.com")
            || low.contains("supabase.co")
            || low.contains("shazam.com")
            || low.contains("youtube.com")
            || low.contains("youtu.be")
            || low.contains("kinopoisk.ru")
            || low.contains("imdb.com")
    };
    let _main_webview = match discord::setup(
        WebViewBuilder::new(),
        presence.clone(),
        bound_addr.port(),
        event_loop.create_proxy(),
    )
    .with_new_window_req_handler(allow_popup)
    .with_url(&app_url)
    .with_autoplay(true)
    .with_devtools(cfg!(debug_assertions))
    .build(&main_window)
    {
        Ok(wv) => wv,
        Err(e) => {
            eprintln!("Не удалось запустить WebView2: {e}");
            return;
        }
    };

    let mut popouts: HashMap<WindowId, (Window, WebView)> = HashMap::new();

    let options_proxy = event_loop.create_proxy();
    event_loop.run(move |event, target, control_flow| {
        *control_flow = ControlFlow::Wait;

        match event {
            Event::WindowEvent {
                window_id,
                event: WindowEvent::CloseRequested,
                ..
            } => {
                if window_id == main_window_id {
                    if hide {
                        if tray.is_none() {
                            tray = tray_icon::Icon::from_rgba(APP_ICON_RGBA.to_vec(), 64, 64)
                                .ok()
                                .and_then(|icon| {
                                    tray_icon::TrayIconBuilder::new()
                                        .with_menu_on_left_click(false)
                                        .with_tooltip("SerialRust")
                                        .with_menu(Box::new(tray_menu.clone()))
                                        .with_icon(icon)
                                        .build()
                                        .ok()
                                });
                        }
                        if tray.is_some() {
                            main_window.set_visible(false);
                            return;
                        }
                    }
                    popouts.clear();
                    *control_flow = ControlFlow::Exit;
                } else {
                    popouts.remove(&window_id);
                }
            }
            Event::UserEvent(user_evt) => match user_evt {
                UserEvent::OpenPopout {
                    url,
                    title,
                    always_on_top,
                } => {
                    let mut pb = WindowBuilder::new()
                        .with_title(format!("{title} — SerialRust Плеер"))
                        .with_inner_size(LogicalSize::new(960.0, 560.0))
                        .with_min_inner_size(LogicalSize::new(420.0, 260.0))
                        .with_always_on_top(always_on_top);
                    if let Some(ic) = load_app_icon() {
                        pb = pb.with_window_icon(Some(ic));
                    }

                    if let Ok(pop_win) = pb.build(target) {
                        if let Ok(pop_wv) = discord::setup(
                            WebViewBuilder::new(),
                            presence.clone(),
                            bound_addr.port(),
                            options_proxy.clone(),
                        )
                        .with_new_window_req_handler(allow_popup)
                        .with_url(&url)
                        .with_autoplay(true)
                        .with_devtools(cfg!(debug_assertions))
                        .build(&pop_win)
                        {
                            let wid = pop_win.id();
                            popouts.insert(wid, (pop_win, pop_wv));
                        }
                    }
                }
                UserEvent::Restore => {
                    main_window.set_visible(true);
                    main_window.set_minimized(false);
                    main_window.set_focus();
                    tray = None;
                }
                UserEvent::Quit => {
                    *control_flow = ControlFlow::Exit;
                }
                UserEvent::SystemSetting(key, value) => {
                    let ok = save_option(&key, value).is_ok();
                    let (startup, hidden) = system_options();
                    hide = hidden;
                    let _ = _main_webview.evaluate_script(&format!(
                        "window.dispatchEvent(new CustomEvent('windowsOptions',{{detail:{{startup:{startup},hide:{hide},ok:{ok}}}}}))"
                    ));
                }
                UserEvent::ToggleFullscreen {
                    target_popout,
                    enabled,
                } => {
                    let target_window = if target_popout {
                        popouts.values().next().map(|(pw, _)| pw)
                    } else {
                        Some(&main_window)
                    };
                    if let Some(w) = target_window {
                        if w.fullscreen().is_some() != enabled {
                            w.set_fullscreen(enabled.then_some(Fullscreen::Borderless(None)));
                        }
                    }
                }
                UserEvent::SetPopoutPin { pinned } => {
                    for (pw, _) in popouts.values() {
                        pw.set_always_on_top(pinned);
                    }
                }
            },
            #[cfg(target_os = "macos")]
            Event::Reopen { .. } => {
                main_window.set_visible(true);
                main_window.set_minimized(false);
                main_window.set_focus();
                tray = None;
            }
            _ => {}
        }
    });
}

#[cfg(target_os = "windows")]
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
#[cfg(target_os = "windows")]
fn system_options() -> (bool, bool) {
    let user = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER);
    (
        user.open_subkey(RUN_KEY)
            .and_then(|k| k.get_value::<String, _>("SerialRust"))
            .is_ok(),
        user.open_subkey(r"Software\SerialRust")
            .and_then(|k| k.get_value::<u32, _>("HideToTray"))
            .unwrap_or(0)
            == 1,
    )
}
#[cfg(target_os = "windows")]
fn save_option(name: &str, value: bool) -> std::io::Result<()> {
    let user = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER);
    if name == "startup" {
        let (run, _) = user.create_subkey(RUN_KEY)?;
        if value {
            run.set_value(
                "SerialRust",
                &format!("\"{}\"", std::env::current_exe()?.display()),
            )
        } else {
            run.delete_value("SerialRust").or_else(|e| {
                if e.kind() == std::io::ErrorKind::NotFound {
                    Ok(())
                } else {
                    Err(e)
                }
            })
        }
    } else {
        user.create_subkey(r"Software\SerialRust")?
            .0
            .set_value("HideToTray", &(value as u32))
    }
}

#[cfg(target_os = "macos")]
fn mac_plist_path() -> Option<std::path::PathBuf> {
    std::env::var("HOME").ok().map(|h| {
        std::path::PathBuf::from(h)
            .join("Library")
            .join("LaunchAgents")
            .join("com.universalrust.serialrust.plist")
    })
}
#[cfg(target_os = "macos")]
fn mac_hide_flag_path() -> Option<std::path::PathBuf> {
    std::env::var("HOME").ok().map(|h| {
        std::path::PathBuf::from(h)
            .join("Library")
            .join("Application Support")
            .join("SerialRust")
            .join("hide_to_tray")
    })
}
#[cfg(target_os = "macos")]
fn system_options() -> (bool, bool) {
    let startup = mac_plist_path().map(|p| p.exists()).unwrap_or(false);
    let hide = mac_hide_flag_path().map(|p| p.exists()).unwrap_or(false);
    (startup, hide)
}
#[cfg(target_os = "macos")]
fn save_option(name: &str, value: bool) -> std::io::Result<()> {
    if name == "startup" {
        let path = mac_plist_path().ok_or_else(|| std::io::Error::other("HOME not set"))?;
        if value {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let exe = std::env::current_exe()?;
            let plist = format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n  <key>Label</key><string>com.universalrust.serialrust</string>\n  <key>ProgramArguments</key><array><string>{}</string></array>\n  <key>RunAtLoad</key><true/>\n</dict>\n</plist>\n",
                exe.display()
            );
            std::fs::write(path, plist)
        } else {
            match std::fs::remove_file(path) {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(e) => Err(e),
            }
        }
    } else {
        let path = mac_hide_flag_path().ok_or_else(|| std::io::Error::other("HOME not set"))?;
        if value {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(path, b"1")
        } else {
            match std::fs::remove_file(path) {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(e) => Err(e),
            }
        }
    }
}
#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn system_options() -> (bool, bool) { (false, false) }
#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn save_option(_name: &str, _value: bool) -> std::io::Result<()> { Ok(()) }
