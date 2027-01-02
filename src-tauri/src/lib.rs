mod notify;
mod shell;
mod usage;

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use agent_dash_core::recent::{Lookup, Recent, RecentSession};
use agent_dash_core::system::{Sampler, SystemSample};
use agent_dash_core::{EndedDetail, Event, Extension, Monitor, SessionStats, Subagent, Target, TrashItem, open, providers, skills};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, RunEvent, State, WindowEvent};

use shell::{Shell, ShellState};

const MIN_INTERVAL_MS: u64 = 1000;
const MAX_INTERVAL_MS: u64 = 60_000;
const RECENT_LIMIT: usize = 50;
const MAX_QUERY_CHARS: usize = 200;

static INTERVAL_MS: AtomicU64 = AtomicU64::new(2000);
static SAMPLING: AtomicBool = AtomicBool::new(true);

pub(crate) type AppState = Arc<Mutex<Monitor>>;
pub(crate) type RecentState = Arc<Mutex<Recent>>;
/// Key and pid of the sessions in the latest snapshot that have a process of their own, handed from the snapshot
/// loop to the system sampler.
type Roots = Arc<Mutex<Vec<(String, u32)>>>;

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poison| poison.into_inner())
}

pub(crate) fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as u64)
}

/// One tick of the refresh loop: the session snapshot.
fn publish(app: &AppHandle, state: &AppState, roots: &Roots) {
    let snapshot = lock(state).snapshot();
    shell::update_tray(app, &snapshot);
    *lock(roots) = snapshot
        .sessions
        .iter()
        .filter_map(|session| Some((session.key.clone(), session.pid?)))
        .collect();
    let _ = app.emit("snapshot", &snapshot);
    // After the page has the snapshot: notifications never hold one back.
    notify::on_snapshot(app, &snapshot);
}

/// Runs `tick` at the refresh interval for as long as the app lives. A tick that panics (a file in a shape no reader
/// expects) is skipped, so one bad moment does not leave the window with numbers that never change again.
fn every_interval(mut tick: impl FnMut() + Send + 'static) {
    std::thread::spawn(move || {
        loop {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(&mut tick));
            std::thread::sleep(Duration::from_millis(INTERVAL_MS.load(Ordering::Relaxed)));
        }
    });
}

/// One tick of the system sampler. It has its own thread, so a slow sample (listing every process on a busy
/// machine) never holds a snapshot back.
fn publish_system(app: &AppHandle, roots: &Roots, sampler: &mut Sampler, sampled: &mut bool) {
    if SAMPLING.load(Ordering::Relaxed) {
        let sessions = lock(roots).clone();
        *sampled = true;
        let _ = app.emit("system", sampler.sample(&sessions));
    } else if std::mem::take(sampled) {
        let _ = app.emit("system", None::<SystemSample>);
    }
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
fn set_system_sampling(enabled: bool) {
    SAMPLING.store(enabled, Ordering::Relaxed);
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SessionDetail {
    stats: SessionStats,
    subagents: Vec<Subagent>,
    timeline: Vec<Event>,
}

#[tauri::command]
async fn session_detail(state: State<'_, AppState>, key: String) -> Result<SessionDetail, String> {
    let state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let monitor = lock(&state);
        match (monitor.stats(&key), monitor.subagents(&key), monitor.timeline(&key)) {
            (Some(stats), Some(subagents), Some(timeline)) => Ok(SessionDetail {
                stats,
                subagents,
                timeline,
            }),
            _ => Err("session is no longer running".to_string()),
        }
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
async fn open_in(state: State<'_, AppState>, key: String, target: Target) -> Result<(), String> {
    let state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = lock(&state)
            .cwd(&key)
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
    let state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        // Listed after the monitor is released: the snapshot loop must not wait for hundreds of skill files.
        let sources = lock(&state).extension_sources();
        sources.list()
    })
    .await
    .map_err(|error| error.to_string())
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

/// Sessions that ended, of every agent CLI that is switched on. The filter text is matched here, not in the UI.
#[tauri::command]
async fn recent_sessions(state: State<'_, AppState>, recent: State<'_, RecentState>, query: String) -> Result<Vec<RecentSession>, String> {
    let (state, recent) = (state.inner().clone(), recent.inner().clone());
    tauri::async_runtime::spawn_blocking(move || {
        let (dir, running, hidden) = {
            let monitor = lock(&state);
            let hidden: HashSet<String> = monitor.disabled().into_iter().collect();
            (monitor.config_dir().map(Path::to_path_buf), monitor.session_keys(), hidden)
        };
        let query: String = query.chars().take(MAX_QUERY_CHARS).collect();
        Ok(lock(&recent).list_all(dir.as_deref(), &running, &hidden, &query, RECENT_LIMIT))
    })
    .await
    .map_err(|error| error.to_string())?
}

/// Everything the detail page shows about an ended session, read once from its file. The key is looked up in the list
/// of ended sessions here.
#[tauri::command]
async fn recent_detail(state: State<'_, AppState>, recent: State<'_, RecentState>, key: String) -> Result<EndedDetail, String> {
    let (state, recent) = (state.inner().clone(), recent.inner().clone());
    tauri::async_runtime::spawn_blocking(move || {
        let (dir, hidden) = {
            let monitor = lock(&state);
            let hidden: HashSet<String> = monitor.disabled().into_iter().collect();
            (monitor.config_dir().map(Path::to_path_buf), hidden)
        };
        // The list is looked up under the lock; the file is read without it, so the list and Folder stay quick.
        let lookup = lock(&recent).lookup(dir.as_deref(), &key, &hidden)?;
        match lookup {
            Lookup::Kept(detail) => Ok(detail),
            Lookup::Read(pending) => {
                let detail = pending.read()?;
                lock(&recent).keep(&key, &detail);
                Ok(detail)
            }
        }
    })
    .await
    .map_err(|error| error.to_string())?
}

/// Shows the project folder of an ended session. The key is looked up in the list of ended sessions here.
#[tauri::command]
async fn open_recent(state: State<'_, AppState>, recent: State<'_, RecentState>, key: String) -> Result<(), String> {
    let (state, recent) = (state.inner().clone(), recent.inner().clone());
    tauri::async_runtime::spawn_blocking(move || {
        let dir = lock(&state).config_dir().map(Path::to_path_buf);
        let project = lock(&recent)
            .project_of(dir.as_deref(), &key)
            .ok_or("That session is not in the list of ended sessions any more.")?;
        if !project.is_dir() {
            return Err(format!("{} no longer exists.", project.display()));
        }
        open(Target::Folder, &project)
    })
    .await
    .map_err(|error| error.to_string())?
}

pub fn run() {
    tauri::Builder::default()
        // First, as the plugin asks: a second start shows the window of the app that already runs, so that two apps never
        // write the same preferences and usage index.
        .plugin(tauri_plugin_single_instance::init(|app, _, _| shell::show_window(app)))
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_autostart::Builder::new().build())
        .manage(AppState::default())
        .manage(RecentState::new(Mutex::new(Recent::with_providers(providers::others()))))
        .invoke_handler(tauri::generate_handler![
            set_interval,
            set_system_sampling,
            session_detail,
            open_in,
            list_extensions,
            remove_extension,
            list_trash,
            restore_extension,
            recent_sessions,
            open_recent,
            recent_detail,
            notify::set_notify_prefs,
            notify::budget_status,
            usage::usage_progress,
            usage::usage_overview,
            usage::usage_report,
            usage::usage_export,
            usage::usage_export_save,
            usage::usage_refresh,
            usage::usage_rebuild,
            usage::usage_tool_uses,
            usage::usage_unpriced_models,
            shell::app_info,
            shell::set_prefs,
            shell::set_agent_enabled,
            shell::set_autostart,
            shell::choose_config_dir,
            shell::reset_config_dir,
            shell::open_trash,
            shell::prices,
            shell::set_price,
            shell::reset_prices,
            shell::open_app_link,
            shell::set_zoom,
            shell::pause_notifications
        ])
        .on_window_event(|window, event| match event {
            WindowEvent::CloseRequested { api, .. } => {
                if shell::on_close(window.app_handle()) {
                    api.prevent_close();
                }
            }
            WindowEvent::Resized(_) | WindowEvent::Moved(_) => shell::on_move(window.app_handle()),
            _ => {}
        })
        .setup(|app| {
            let handle = app.handle().clone();
            let data_dir = app.path().app_data_dir().ok();
            let shell: ShellState = Arc::new(Shell::load(data_dir.as_deref()));
            let (config, _) = shell.config();
            let state = app.state::<AppState>().inner().clone();
            let disabled = shell.prefs().disabled_agents;
            {
                let mut monitor = lock(&state);
                *monitor = Monitor::new(config.clone());
                monitor.set_disabled(disabled.clone());
                monitor.set_quiet_minutes(shell.prefs().notify.quiet_minutes);
            }
            // A desktop without a tray (some Linux sessions) still gets the window.
            let _ = shell::build_tray(&handle, &shell);
            app.manage(notify::Notifier::new(shell.prefs().notify));
            notify::listen(&handle);
            app.manage(shell.clone());
            app.manage(usage::spawn(data_dir, config, disabled));
            shell::restore_window(&handle, &shell);
            let roots = Roots::default();
            let (snapshots, snapshot_roots) = (handle.clone(), roots.clone());
            every_interval(move || publish(&snapshots, &state, &snapshot_roots));
            let (mut sampler, mut sampled) = (Sampler::new(), false);
            every_interval(move || publish_system(&handle, &roots, &mut sampler, &mut sampled));
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while running the app")
        .run(|app, event| match event {
            // Quitting from the macOS menu or logging out closes no window, so the place is kept here.
            RunEvent::Exit => shell::on_exit(app),
            // A click on the Dock icon while the window is hidden.
            #[cfg(target_os = "macos")]
            RunEvent::Reopen { .. } => shell::show_window(app),
            _ => {}
        });
}
