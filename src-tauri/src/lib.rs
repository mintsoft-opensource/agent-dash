use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use agent_gui_core::{Event, Extension, Monitor, Target, TrashItem, open, skills};
use tauri::{AppHandle, Emitter, Manager, State};

const MIN_INTERVAL_MS: u64 = 1000;
const MAX_INTERVAL_MS: u64 = 60_000;

static INTERVAL_MS: AtomicU64 = AtomicU64::new(2000);

type AppState = Arc<Mutex<Monitor>>;

fn lock(state: &AppState) -> MutexGuard<'_, Monitor> {
    state.lock().unwrap_or_else(|poison| poison.into_inner())
}

fn publish(app: &AppHandle, state: &AppState) -> bool {
    let snapshot = lock(state).snapshot();
    app.emit("snapshot", &snapshot).is_ok()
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
        .manage(AppState::default())
        .invoke_handler(tauri::generate_handler![
            set_interval,
            timeline,
            open_in,
            list_extensions,
            remove_extension,
            list_trash,
            restore_extension
        ])
        .setup(|app| {
            let handle = app.handle().clone();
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
