use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use agent_gui_core::{Event, Extension, Monitor, Snapshot, Subagent, Target, TrashItem, open, skills};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, State, Wry};

const MIN_INTERVAL_MS: u64 = 1000;
const MAX_INTERVAL_MS: u64 = 60_000;
const TRAY_ID: &str = "main";

static INTERVAL_MS: AtomicU64 = AtomicU64::new(2000);

type AppState = Arc<Mutex<Monitor>>;

/// The tray's first menu line, which repeats the tooltip for desktops that do not show tray tooltips.
struct TrayStatus {
    item: MenuItem<Wry>,
    shown: Mutex<String>,
}

fn lock(state: &AppState) -> MutexGuard<'_, Monitor> {
    state.lock().unwrap_or_else(|poison| poison.into_inner())
}

fn publish(app: &AppHandle, state: &AppState) -> bool {
    let snapshot = lock(state).snapshot();
    update_tray(app, &snapshot);
    app.emit("snapshot", &snapshot).is_ok()
}

/// "2 need input · 1 working" for the tray, from the session statuses of one snapshot.
fn tray_summary(statuses: &[&str]) -> String {
    let count = |status: &str| statuses.iter().filter(|value| **value == status).count();
    let (waiting, working) = (count("waiting"), count("busy"));
    match (waiting, working) {
        (0, 0) if statuses.is_empty() => "no sessions".into(),
        (0, 0) => format!("{} idle", statuses.len()),
        (0, working) => format!("{working} working"),
        (waiting, 0) => format!("{waiting} need{} input", if waiting == 1 { "s" } else { "" }),
        (waiting, working) => format!("{waiting} need{} input · {working} working", if waiting == 1 { "s" } else { "" }),
    }
}

fn update_tray(app: &AppHandle, snapshot: &Snapshot) {
    let Some(status) = app.try_state::<TrayStatus>() else { return };
    let statuses: Vec<&str> = snapshot.sessions.iter().map(|session| session.status.as_str()).collect();
    let summary = tray_summary(&statuses);
    let mut shown = status.shown.lock().unwrap_or_else(|poison| poison.into_inner());
    if *shown == summary {
        return;
    }
    let _ = status.item.set_text(&summary);
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        let _ = tray.set_tooltip(Some(format!("agent-gui — {summary}")));
    }
    *shown = summary;
}

fn show_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

fn build_tray(app: &AppHandle) -> tauri::Result<()> {
    let status = MenuItem::with_id(app, "status", "starting…", false, None::<&str>)?;
    let show = MenuItem::with_id(app, "show", "Show agent-gui", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&status, &show, &quit])?;
    let mut tray = TrayIconBuilder::with_id(TRAY_ID)
        .tooltip("agent-gui")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "show" => show_window(app),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_window(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    app.manage(TrayStatus {
        item: status,
        shown: Mutex::new(String::new()),
    });
    Ok(())
}

#[tauri::command]
fn set_interval(ms: u64) -> Result<u64, String> {
    if !(MIN_INTERVAL_MS..=MAX_INTERVAL_MS).contains(&ms) {
        return Err(format!("interval must be between {MIN_INTERVAL_MS} and {MAX_INTERVAL_MS} ms"));
    }
    INTERVAL_MS.store(ms, Ordering::Relaxed);
    Ok(ms)
}

#[tauri::command]
async fn timeline(state: State<'_, AppState>, session_id: String) -> Result<Vec<Event>, String> {
    let state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        lock(&state)
            .timeline(&session_id)
            .ok_or_else(|| "session is no longer running".to_string())
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
async fn subagents(state: State<'_, AppState>, session_id: String) -> Result<Vec<Subagent>, String> {
    let state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        lock(&state)
            .subagents(&session_id)
            .ok_or_else(|| "session is no longer running".to_string())
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
async fn open_in(state: State<'_, AppState>, session_id: String, target: Target) -> Result<(), String> {
    let state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = lock(&state)
            .cwd(&session_id)
            .map(ToOwned::to_owned)
            .ok_or("session is no longer running")?;
        open(target, &dir)
    })
    .await
    .map_err(|error| error.to_string())?
}

fn places(state: &AppState) -> Result<(PathBuf, Vec<PathBuf>), String> {
    let monitor = lock(state);
    let dir = monitor.config_dir().ok_or("Claude Code config folder not found")?.to_path_buf();
    Ok((dir, monitor.project_dirs()))
}

async fn blocking<T: Send + 'static>(
    state: State<'_, AppState>,
    job: impl FnOnce(PathBuf, Vec<PathBuf>) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (dir, projects) = places(&state)?;
        job(dir, projects)
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
async fn list_extensions(state: State<'_, AppState>) -> Result<Vec<Extension>, String> {
    blocking(state, |dir, projects| Ok(skills::list(&dir, &projects))).await
}

#[tauri::command]
async fn remove_extension(state: State<'_, AppState>, id: String) -> Result<TrashItem, String> {
    blocking(state, move |dir, projects| skills::remove(&dir, &projects, &id)).await
}

#[tauri::command]
async fn list_trash(state: State<'_, AppState>) -> Result<Vec<TrashItem>, String> {
    blocking(state, |dir, projects| Ok(skills::trash(&dir, &projects))).await
}

#[tauri::command]
async fn restore_extension(state: State<'_, AppState>, id: String) -> Result<(), String> {
    blocking(state, move |dir, projects| skills::restore(&dir, &projects, &id)).await
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_notification::init())
        .manage(AppState::default())
        .invoke_handler(tauri::generate_handler![
            set_interval,
            timeline,
            subagents,
            open_in,
            list_extensions,
            remove_extension,
            list_trash,
            restore_extension
        ])
        .setup(|app| {
            let handle = app.handle().clone();
            // A desktop without a tray (some Linux sessions) still gets the window.
            let _ = build_tray(&handle);
            let state = app.state::<AppState>().inner().clone();
            std::thread::spawn(move || {
                while publish(&handle, &state) {
                    std::thread::sleep(Duration::from_millis(INTERVAL_MS.load(Ordering::Relaxed)));
                }
            });
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running agent-gui");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summarizes_sessions_for_the_tray() {
        assert_eq!(tray_summary(&[]), "no sessions");
        assert_eq!(tray_summary(&["idle", "idle"]), "2 idle");
        assert_eq!(tray_summary(&["busy", "idle"]), "1 working");
        assert_eq!(tray_summary(&["waiting"]), "1 needs input");
        assert_eq!(tray_summary(&["waiting", "waiting", "busy", "idle"]), "2 need input · 1 working");
    }
}
