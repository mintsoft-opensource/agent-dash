//! Window, tray, native dialogs and the preferences Rust needs before the page has loaded.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use agent_dash_core::notify::{Attention, NotifyPrefs, read_notify};
use agent_dash_core::recent::Recent;
use agent_dash_core::{
    CustomPrice, Monitor, PriceRow, Prices, Snapshot, Target, config_dir, customize, open, open_link, price_table, providers, read_prices,
    set_custom_prices, skills, store, validate_config_dir,
};
use serde::{Deserialize, Serialize};
use tauri::image::Image;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, State, Wry};
use tauri_plugin_autostart::ManagerExt;

use crate::usage::UsageState;
use crate::{AppState, RecentState, lock, now_ms};

/// The name people see. Crate, package and identifier names are renamed separately.
pub const APP_NAME: &str = "AGENT-DASH";
const TRAY_ID: &str = "main";
const WINDOW: &str = "main";
const PAUSE_MS: u64 = 60 * 60 * 1000;
const MAX_PAUSE_MINUTES: u32 = 24 * 60;
const MENU_SESSIONS: usize = 12;
const MENU_LABEL_CHARS: usize = 64;
const MIN_ZOOM: f64 = 0.8;
const MAX_ZOOM: f64 = 1.5;
const REPOSITORY: &str = "https://github.com/mintsoft-opensource/agent-dash";

/// The app's own web pages. The UI names one; the address never comes from the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Link {
    Repository,
    Releases,
    Issues,
}

pub fn link_url(link: Link) -> String {
    match link {
        Link::Repository => REPOSITORY.to_string(),
        Link::Releases => format!("{REPOSITORY}/releases"),
        Link::Issues => format!("{REPOSITORY}/issues"),
    }
}

/// Size in logical pixels, position in physical ones (as the window system reports them).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowPlace {
    pub width: f64,
    pub height: f64,
    pub x: i32,
    pub y: i32,
    pub maximized: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Prefs {
    /// Claude Code folder to read instead of `$CLAUDE_CONFIG_DIR` / `~/.claude`.
    pub config_dir: Option<String>,
    pub start_minimized: bool,
    pub close_to_tray: bool,
    pub always_on_top: bool,
    pub window: Option<WindowPlace>,
    /// Ids of the agent CLIs that are switched off: their sessions, usage and skills are not read.
    pub disabled_agents: Vec<String>,
    /// Prices the user set, by price list line; every other line keeps the app's own.
    #[serde(deserialize_with = "read_prices")]
    pub prices: Prices,
    /// Notification and budget settings, as the page last handed them over.
    #[serde(deserialize_with = "read_notify")]
    pub notify: NotifyPrefs,
}

pub struct Shell {
    prefs: Mutex<Prefs>,
    /// Held while the preferences are written.
    saving: Mutex<()>,
    file: Option<PathBuf>,
    paused_until: AtomicU64,
    /// What the tray menu was built from, to rebuild it only when that changes.
    tray_key: Mutex<String>,
    /// The state the tray icon shows now.
    tray_icon: Mutex<Option<TrayState>>,
    tray_ready: AtomicBool,
}

pub type ShellState = Arc<Shell>;

impl Shell {
    pub fn load(data_dir: Option<&Path>) -> Shell {
        let file = data_dir.map(|dir| dir.join("prefs.json"));
        let mut prefs: Prefs = file.as_deref().and_then(store::read).unwrap_or_default();
        prefs.window = prefs.window.filter(sane_place);
        set_custom_prices(prefs.prices.clone());
        Shell {
            prefs: Mutex::new(prefs),
            saving: Mutex::new(()),
            file,
            paused_until: AtomicU64::new(0),
            tray_key: Mutex::new(String::new()),
            tray_icon: Mutex::new(None),
            tray_ready: AtomicBool::new(false),
        }
    }

    pub fn prefs(&self) -> Prefs {
        lock(&self.prefs).clone()
    }

    pub fn paused_until(&self) -> u64 {
        self.paused_until.load(Ordering::Relaxed)
    }

    /// Keeps checked notification settings.
    pub fn set_notify(&self, notify: NotifyPrefs) -> Result<(), String> {
        let before = std::mem::replace(&mut lock(&self.prefs).notify, notify);
        self.save().inspect_err(|_| lock(&self.prefs).notify = before)
    }

    /// Writes the preferences as they are now. One save at a time: two would share the temporary file, and an older copy
    /// could land last.
    pub fn save(&self) -> Result<(), String> {
        let _saving = lock(&self.saving);
        let Some(file) = self.file.as_deref() else {
            return Err("The app data folder was not found, so preferences are not kept.".into());
        };
        let (reading, _) = self.config();
        for keep_out in [config_dir(), reading].into_iter().flatten() {
            if store::inside(file, &keep_out) {
                return Err("Preferences are not saved inside the Claude Code folder.".into());
            }
        }
        store::write(file, &self.prefs(), None).map_err(|error| format!("Could not save preferences: {error}"))
    }

    /// Changes the user's prices, saves them, and only then makes every estimate use them.
    fn edit_prices(&self, edit: impl FnOnce(&mut Prices) -> Result<(), String>) -> Result<(), String> {
        let before = self.prefs().prices;
        let mut prices = before.clone();
        edit(&mut prices)?;
        lock(&self.prefs).prices = prices.clone();
        if let Err(error) = self.save() {
            lock(&self.prefs).prices = before;
            return Err(error);
        }
        set_custom_prices(prices);
        Ok(())
    }

    /// The folder to read and, when the chosen one is no longer usable, why the default is used instead.
    pub fn config(&self) -> (Option<PathBuf>, Option<String>) {
        match self.prefs().config_dir {
            Some(chosen) => match validate_config_dir(Path::new(&chosen)) {
                Ok(dir) => (Some(dir), None),
                Err(error) => (config_dir(), Some(error)),
            },
            None => (config_dir(), None),
        }
    }

    /// Keeps the window's size and position in memory; they are written when the window closes or the app exits.
    pub fn remember(&self, app: &AppHandle) {
        let Some(window) = app.get_webview_window(WINDOW) else { return };
        if window.is_minimized().unwrap_or(false) || !window.is_visible().unwrap_or(false) {
            return;
        }
        let mut prefs = lock(&self.prefs);
        if window.is_maximized().unwrap_or(false) {
            if let Some(place) = prefs.window.as_mut() {
                place.maximized = true;
            }
            return;
        }
        let (Ok(size), Ok(position), Ok(scale)) = (window.inner_size(), window.outer_position(), window.scale_factor()) else {
            return;
        };
        let size = size.to_logical::<f64>(scale);
        let place = WindowPlace {
            width: size.width,
            height: size.height,
            x: position.x,
            y: position.y,
            maximized: false,
        };
        if sane_place(&place) {
            prefs.window = Some(place);
        }
    }
}

fn sane_place(place: &WindowPlace) -> bool {
    (320.0..=16_384.0).contains(&place.width) && (240.0..=16_384.0).contains(&place.height)
}

/// Whether a window's top-left corner would land on one of the monitors `(x, y, width, height)`, with room to grab it.
pub fn on_a_monitor(x: i32, y: i32, monitors: &[(i32, i32, u32, u32)]) -> bool {
    monitors.iter().any(|&(left, top, width, height)| {
        let (right, bottom) = (left.saturating_add_unsigned(width), top.saturating_add_unsigned(height));
        x >= left - 16 && x < right - 120 && y >= top - 16 && y < bottom - 80
    })
}

/// Applies the remembered place and shows the window, unless it should start in the tray.
pub fn restore_window(app: &AppHandle, shell: &Shell) {
    let Some(window) = app.get_webview_window(WINDOW) else { return };
    let prefs = shell.prefs();
    if let Some(place) = prefs.window {
        let _ = window.set_size(LogicalSize::new(place.width, place.height));
        let monitors: Vec<(i32, i32, u32, u32)> = window
            .available_monitors()
            .unwrap_or_default()
            .iter()
            .map(|monitor| {
                (
                    monitor.position().x,
                    monitor.position().y,
                    monitor.size().width,
                    monitor.size().height,
                )
            })
            .collect();
        if on_a_monitor(place.x, place.y, &monitors) {
            let _ = window.set_position(PhysicalPosition::new(place.x, place.y));
        }
        if place.maximized {
            let _ = window.maximize();
        }
    }
    let _ = window.set_always_on_top(prefs.always_on_top);
    if !(prefs.start_minimized && shell.tray_ready.load(Ordering::Relaxed)) {
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// `true` when the close was turned into "hide to the tray".
pub fn on_close(app: &AppHandle) -> bool {
    let Some(shell) = app.try_state::<ShellState>() else { return false };
    shell.remember(app);
    let _ = shell.save();
    let to_tray = shell.prefs().close_to_tray && shell.tray_ready.load(Ordering::Relaxed);
    if to_tray && let Some(window) = app.get_webview_window(WINDOW) {
        let _ = window.hide();
    }
    to_tray
}

/// Keeps the window's place when the app exits.
pub fn on_exit(app: &AppHandle) {
    if let Some(shell) = app.try_state::<ShellState>() {
        shell.remember(app);
        let _ = shell.save();
    }
}

pub fn on_move(app: &AppHandle) {
    if let Some(shell) = app.try_state::<ShellState>() {
        shell.remember(app);
    }
}

pub fn show_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(WINDOW) {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

/// What the tray says about a session: its status and why it may need the user.
pub type TrayMark<'a> = (&'a str, Option<Attention>);

/// "2 need input · 1 quiet · 3 working" for the tray, from the sessions of one snapshot. A quiet session is not
/// counted as working too.
pub fn tray_summary(sessions: &[TrayMark]) -> String {
    let asks = |why: Attention| sessions.iter().filter(|(_, attention)| *attention == Some(why)).count();
    let (waiting, quiet) = (asks(Attention::Input), asks(Attention::Quiet));
    let working = sessions
        .iter()
        .filter(|(status, attention)| *status == "busy" && attention.is_none())
        .count();
    let parts: Vec<String> = [
        (waiting, if waiting == 1 { "needs input" } else { "need input" }),
        (quiet, "quiet"),
        (working, "working"),
    ]
    .into_iter()
    .filter(|(count, _)| *count > 0)
    .map(|(count, word)| format!("{count} {word}"))
    .collect();
    match parts.is_empty() {
        false => parts.join(" · "),
        true if sessions.is_empty() => "no sessions".into(),
        true => format!("{} idle", sessions.len()),
    }
}

/// What the tray icon shows. A session that may need the user outranks one that works, which outranks idle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayState {
    Idle,
    Working,
    Waiting,
}

pub fn tray_state(sessions: &[TrayMark]) -> TrayState {
    if sessions.iter().any(|(_, attention)| attention.is_some()) {
        TrayState::Waiting
    } else if sessions.iter().any(|(status, _)| *status == "busy") {
        TrayState::Working
    } else {
        TrayState::Idle
    }
}

/// The PNG for a state, pre-rendered from `assets/brand/tray*.svg` at 32px and 64px (`@2x`), and whether it is a
/// macOS template image. macOS gets the black template for idle, so the menu bar tints it; the waiting and working
/// icons carry colour and are drawn as they are.
pub fn tray_png(state: TrayState, large: bool, macos: bool) -> (&'static [u8], bool) {
    macro_rules! pair {
        ($name:literal) => {
            if large {
                include_bytes!(concat!("../icons/tray/", $name, "@2x.png")).as_slice()
            } else {
                include_bytes!(concat!("../icons/tray/", $name, ".png")).as_slice()
            }
        };
    }
    match state {
        TrayState::Idle if macos => (pair!("tray-template"), true),
        TrayState::Idle => (pair!("tray"), false),
        TrayState::Working => (pair!("tray-working"), false),
        TrayState::Waiting => (pair!("tray-waiting"), false),
    }
}

/// The 64px icons on macOS (the menu bar scales them to its height) and on a display scaled 150% or more.
fn large_tray_icon(app: &AppHandle) -> bool {
    cfg!(target_os = "macos")
        || app
            .primary_monitor()
            .ok()
            .flatten()
            .is_some_and(|monitor| monitor.scale_factor() >= 1.5)
}

fn tray_image(app: &AppHandle, state: TrayState) -> Option<(Image<'static>, bool)> {
    let (png, template) = tray_png(state, large_tray_icon(app), cfg!(target_os = "macos"));
    Some((Image::from_bytes(png).ok()?, template))
}

/// "name — title", cut to fit a menu.
pub fn menu_label(name: &str, title: Option<&str>) -> String {
    let full = match title.map(str::trim).filter(|title| !title.is_empty()) {
        Some(title) => format!("{name} — {title}"),
        None => name.to_string(),
    };
    if full.chars().count() <= MENU_LABEL_CHARS {
        return full;
    }
    let mut cut: String = full.chars().take(MENU_LABEL_CHARS - 1).collect();
    cut.push('…');
    cut
}

fn tray_menu(app: &AppHandle, summary: &str, waiting: &[(String, String)], paused: bool) -> tauri::Result<Menu<Wry>> {
    let menu = Menu::new(app)?;
    menu.append(&MenuItem::with_id(app, "status", summary, false, None::<&str>)?)?;
    menu.append(&MenuItem::with_id(app, "show", format!("Show {APP_NAME}"), true, None::<&str>)?)?;
    let sessions = Submenu::with_id(app, "waiting", format!("Needs you ({})", waiting.len()), !waiting.is_empty())?;
    for (id, label) in waiting {
        sessions.append(&MenuItem::with_id(app, format!("session:{id}"), label, true, None::<&str>)?)?;
    }
    menu.append(&sessions)?;
    let pause = if paused {
        "Resume notifications"
    } else {
        "Pause notifications for 1 hour"
    };
    menu.append(&MenuItem::with_id(app, "pause", pause, true, None::<&str>)?)?;
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    menu.append(&MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?)?;
    Ok(menu)
}

/// Rebuilds the tray menu and tooltip when the summary, the waiting sessions or the pause changed.
pub fn update_tray(app: &AppHandle, snapshot: &Snapshot) {
    let Some(shell) = app.try_state::<ShellState>() else { return };
    if !shell.tray_ready.load(Ordering::Relaxed) {
        return;
    }
    let marks: Vec<TrayMark> = snapshot
        .sessions
        .iter()
        .map(|session| (session.status.as_str(), session.attention))
        .collect();
    let summary = tray_summary(&marks);
    let listed = |why: Attention| snapshot.sessions.iter().filter(move |session| session.attention == Some(why));
    let waiting: Vec<(String, String)> = listed(Attention::Input)
        .chain(listed(Attention::Quiet))
        .take(MENU_SESSIONS)
        .map(|session| (session.key.clone(), menu_label(&session.name, session.title.as_deref())))
        .collect();
    let paused = shell.paused_until.load(Ordering::Relaxed) > now_ms();
    let key = format!("{summary}\n{paused}\n{waiting:?}");
    // The lock is let go before the menu is built: building waits for the main thread, which may be waiting for this
    // lock in `set_pause`. A pause that arrives meanwhile clears the key, and the next snapshot builds again.
    if std::mem::replace(&mut *lock(&shell.tray_key), key.clone()) == key {
        return;
    }
    let (Ok(menu), Some(tray)) = (tray_menu(app, &summary, &waiting, paused), app.tray_by_id(TRAY_ID)) else {
        lock(&shell.tray_key).clear();
        return;
    };
    let state = tray_state(&marks);
    let shown = *lock(&shell.tray_icon);
    if shown != Some(state)
        && let Some((image, template)) = tray_image(app, state)
    {
        let set = if template {
            tray.set_icon_templated(Some(image))
        } else {
            tray.set_icon(Some(image))
        };
        if set.is_ok() {
            *lock(&shell.tray_icon) = Some(state);
        }
    }
    let _ = tray.set_menu(Some(menu));
    let _ = tray.set_tooltip(Some(format!("{APP_NAME} — {summary}")));
}

fn set_pause(app: &AppHandle, shell: &Shell, until: u64) -> u64 {
    shell.paused_until.store(until, Ordering::Relaxed);
    lock(&shell.tray_key).clear();
    let _ = app.emit("notifications-paused", until);
    until
}

pub fn build_tray(app: &AppHandle, shell: &Shell) -> tauri::Result<()> {
    let menu = tray_menu(app, "starting…", &[], false)?;
    let mut tray = TrayIconBuilder::with_id(TRAY_ID)
        .tooltip(APP_NAME)
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| {
            let Some(shell) = app.try_state::<ShellState>() else { return };
            match event.id().as_ref() {
                "show" => show_window(app),
                "quit" => {
                    shell.remember(app);
                    let _ = shell.save();
                    app.exit(0);
                }
                "pause" => {
                    let now = now_ms();
                    let paused = shell.paused_until.load(Ordering::Relaxed) > now;
                    set_pause(app, &shell, if paused { 0 } else { now + PAUSE_MS });
                }
                id => {
                    if let Some(session) = id.strip_prefix("session:") {
                        show_window(app);
                        let _ = app.emit("select-session", session);
                    }
                }
            }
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
    match tray_image(app, TrayState::Idle) {
        Some((image, true)) => tray = tray.icon_templated(image),
        Some((image, false)) => tray = tray.icon(image),
        None => {
            if let Some(icon) = app.default_window_icon() {
                tray = tray.icon(icon.clone());
            }
        }
    }
    tray.build(app)?;
    *lock(&shell.tray_icon) = Some(TrayState::Idle);
    shell.tray_ready.store(true, Ordering::Relaxed);
    Ok(())
}

/// Shows a native dialog from the main thread and waits for the answer on the calling (worker) thread.
fn ask<F>(app: &AppHandle, dialog: impl FnOnce() -> F + Send + 'static) -> Option<PathBuf>
where
    F: Future<Output = Option<rfd::FileHandle>> + Send + 'static,
{
    let (sender, receiver) = std::sync::mpsc::channel();
    app.run_on_main_thread(move || {
        let answer = dialog();
        std::thread::spawn(move || {
            let _ = sender.send(tauri::async_runtime::block_on(answer).map(|file| file.path().to_path_buf()));
        });
    })
    .ok()?;
    receiver.recv().ok().flatten()
}

pub fn save_dialog(app: &AppHandle, name: &str, extension: &str) -> Option<PathBuf> {
    let (name, extension) = (name.to_string(), extension.to_string());
    ask(app, move || {
        rfd::AsyncFileDialog::new()
            .set_file_name(name)
            .add_filter(extension.to_uppercase(), &[extension])
            .save_file()
    })
}

fn folder_dialog(app: &AppHandle, title: &str) -> Option<PathBuf> {
    let title = title.to_string();
    ask(app, move || rfd::AsyncFileDialog::new().set_title(title).pick_folder())
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    name: &'static str,
    version: String,
    prefs: Prefs,
    /// The Claude Code folder being read, and the one used without an override.
    config_dir: Option<String>,
    default_config_dir: Option<String>,
    config_dir_error: Option<String>,
    autostart: bool,
    tray: bool,
    data_dir: Option<String>,
    usage_cache: Option<String>,
    usage_cache_bytes: u64,
    trash_dirs: Vec<String>,
    paused_until: u64,
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn places(state: &AppState) -> Result<(PathBuf, Vec<PathBuf>), String> {
    let monitor = lock(state);
    let dir = monitor.config_dir().ok_or("Claude Code config folder not found")?.to_path_buf();
    Ok((dir, monitor.project_dirs()))
}

#[tauri::command]
pub async fn app_info(
    app: AppHandle,
    state: State<'_, AppState>,
    shell: State<'_, ShellState>,
    usage: State<'_, UsageState>,
) -> Result<AppInfo, String> {
    let (state, shell, usage) = (state.inner().clone(), shell.inner().clone(), usage.inner().clone());
    tauri::async_runtime::spawn_blocking(move || {
        let (config, config_dir_error) = shell.config();
        let usage_cache = usage.cache_path();
        AppInfo {
            name: APP_NAME,
            version: app.package_info().version.to_string(),
            prefs: shell.prefs(),
            config_dir: config.as_deref().map(text),
            default_config_dir: config_dir().as_deref().map(text),
            config_dir_error,
            autostart: app.autolaunch().is_enabled().unwrap_or(false),
            tray: shell.tray_ready.load(Ordering::Relaxed),
            data_dir: app.path().app_data_dir().ok().as_deref().map(text),
            usage_cache_bytes: usage_cache.as_deref().map_or(0, store::size),
            usage_cache: usage_cache.as_deref().map(text),
            trash_dirs: places(&state)
                .map(|(dir, projects)| skills::trash_dirs(&dir, &projects).iter().map(|dir| text(dir)).collect())
                .unwrap_or_default(),
            paused_until: shell.paused_until.load(Ordering::Relaxed),
        }
    })
    .await
    .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn set_prefs(
    app: AppHandle,
    shell: State<'_, ShellState>,
    start_minimized: Option<bool>,
    close_to_tray: Option<bool>,
    always_on_top: Option<bool>,
) -> Result<Prefs, String> {
    {
        let mut prefs = lock(&shell.prefs);
        prefs.start_minimized = start_minimized.unwrap_or(prefs.start_minimized);
        prefs.close_to_tray = close_to_tray.unwrap_or(prefs.close_to_tray);
        prefs.always_on_top = always_on_top.unwrap_or(prefs.always_on_top);
    }
    if let (Some(on_top), Some(window)) = (always_on_top, app.get_webview_window(WINDOW)) {
        window.set_always_on_top(on_top).map_err(|error| error.to_string())?;
    }
    shell.save()?;
    Ok(shell.prefs())
}

#[tauri::command]
pub fn set_autostart(app: AppHandle, enabled: bool) -> Result<bool, String> {
    let launcher = app.autolaunch();
    let result = if enabled { launcher.enable() } else { launcher.disable() };
    result.map_err(|error| format!("Could not change launch at login: {error}"))?;
    launcher.is_enabled().map_err(|error| error.to_string())
}

/// Switches one agent CLI on or off. The id must be one the app knows; the choice is kept in the preferences and
/// applies to the monitor, the list of ended sessions (through the monitor) and the usage index.
#[tauri::command]
pub async fn set_agent_enabled(app: AppHandle, shell: State<'_, ShellState>, id: String, enabled: bool) -> Result<Prefs, String> {
    if !providers::ids().contains(&id.as_str()) {
        return Err(format!("{id} is not an agent this app reads."));
    }
    let shell = shell.inner().clone();
    // Off the main thread: a snapshot or an indexing pass may hold the locks for seconds.
    tauri::async_runtime::spawn_blocking(move || {
        let disabled = {
            let mut prefs = lock(&shell.prefs);
            prefs
                .disabled_agents
                .retain(|known| *known != id && providers::ids().contains(&known.as_str()));
            if !enabled {
                prefs.disabled_agents.push(id);
            }
            prefs.disabled_agents.sort();
            prefs.disabled_agents.clone()
        };
        if let Some(state) = app.try_state::<AppState>() {
            lock(&state).set_disabled(disabled.clone());
        }
        if let Some(usage) = app.try_state::<UsageState>() {
            usage.hide(disabled);
        }
        shell.save()?;
        Ok(shell.prefs())
    })
    .await
    .map_err(|error| error.to_string())?
}

/// Points every reader at another Claude Code folder: the monitor, the recent list and the usage index.
fn apply_config(app: &AppHandle, dir: Option<PathBuf>) {
    let prefs = app.try_state::<ShellState>().map(|shell| shell.prefs()).unwrap_or_default();
    if let Some(state) = app.try_state::<AppState>() {
        let mut monitor = lock(&state);
        *monitor = Monitor::new(dir.clone());
        monitor.set_quiet_minutes(prefs.notify.quiet_minutes);
        monitor.set_disabled(prefs.disabled_agents);
    }
    if let Some(recent) = app.try_state::<RecentState>() {
        *lock(&recent) = Recent::with_providers(providers::others());
    }
    if let Some(usage) = app.try_state::<UsageState>() {
        usage.switch(dir);
    }
}

/// Opens a folder picker in Rust and validates the choice there. `None` when the picker was cancelled.
#[tauri::command]
pub async fn choose_config_dir(app: AppHandle, shell: State<'_, ShellState>) -> Result<Option<String>, String> {
    let shell = shell.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let Some(picked) = folder_dialog(&app, "Choose the Claude Code folder") else {
            return Ok(None);
        };
        let dir = validate_config_dir(&picked)?;
        let before = lock(&shell.prefs).config_dir.replace(text(&dir));
        if let Err(error) = shell.save() {
            lock(&shell.prefs).config_dir = before;
            return Err(error);
        }
        apply_config(&app, Some(dir.clone()));
        Ok(Some(text(&dir)))
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn reset_config_dir(app: AppHandle, shell: State<'_, ShellState>) -> Result<Option<String>, String> {
    let shell = shell.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        lock(&shell.prefs).config_dir = None;
        shell.save()?;
        let dir = config_dir();
        apply_config(&app, dir.clone());
        Ok(dir.as_deref().map(text))
    })
    .await
    .map_err(|error| error.to_string())?
}

/// Shows the trash folder of the user's Claude Code folder in the file manager.
#[tauri::command]
pub async fn open_trash(state: State<'_, AppState>) -> Result<(), String> {
    let state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (dir, projects) = places(&state)?;
        let trash = skills::trash_dirs(&dir, &projects)
            .into_iter()
            .next()
            .ok_or("The trash is empty: nothing has been deleted yet.")?;
        open(Target::Folder, &trash)
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub fn open_app_link(link: Link) -> Result<(), String> {
    open_link(&link_url(link))
}

/// Scales the whole page, like the browser zoom. The UI's text sizes are fixed, so this is the font size setting.
#[tauri::command]
pub fn set_zoom(app: AppHandle, scale: f64) -> Result<f64, String> {
    if !scale.is_finite() || !(MIN_ZOOM..=MAX_ZOOM).contains(&scale) {
        return Err(format!("zoom must be between {MIN_ZOOM} and {MAX_ZOOM}"));
    }
    let window = app.get_webview_window(WINDOW).ok_or("The window is not open.")?;
    window.set_zoom(scale).map_err(|error| error.to_string())?;
    Ok(scale)
}

#[tauri::command]
pub fn prices() -> Vec<PriceRow> {
    price_table()
}

/// Sets the price of one line of the price list, or takes the user's price away when `price` is left out. Returns the new
/// list. Costs are worked out when they are asked for, so past usage follows at once; the usage pass tells open views.
#[tauri::command]
pub fn set_price(
    shell: State<'_, ShellState>,
    usage: State<'_, UsageState>,
    model: String,
    price: Option<CustomPrice>,
) -> Result<Vec<PriceRow>, String> {
    shell.edit_prices(|prices| customize(prices, &model, price))?;
    usage.refresh();
    Ok(price_table())
}

/// Takes back every price the user set.
#[tauri::command]
pub fn reset_prices(shell: State<'_, ShellState>, usage: State<'_, UsageState>) -> Result<Vec<PriceRow>, String> {
    shell.edit_prices(|prices| {
        prices.clear();
        Ok(())
    })?;
    usage.refresh();
    Ok(price_table())
}

/// Pauses desktop notifications for some minutes; 0 resumes them. Returns the time the pause ends (0 = not paused).
#[tauri::command]
pub fn pause_notifications(app: AppHandle, shell: State<'_, ShellState>, minutes: u32) -> u64 {
    let until = match minutes.min(MAX_PAUSE_MINUTES) {
        0 => 0,
        minutes => now_ms() + u64::from(minutes) * 60_000,
    };
    set_pause(&app, &shell, until)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PRICE: CustomPrice = CustomPrice {
        input: 1.0,
        output: 2.0,
        cache_read: 0.5,
        cache_write_5m: None,
        cache_write_1h: None,
    };

    // One test for the price edits: they share the process-wide price list.
    const IDLE: TrayMark = ("idle", None);
    const BUSY: TrayMark = ("busy", None);
    const WAITING: TrayMark = ("waiting", Some(Attention::Input));
    const QUIET: TrayMark = ("busy", Some(Attention::Quiet));

    #[test]
    fn keeps_prices_across_a_restart_and_takes_them_back_when_saving_fails() {
        let dir = std::env::temp_dir().join(format!("agent-dash-shell-{}-prices", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let listed = |model: &str| price_table().iter().any(|row| row.model == model && row.custom);

        let shell = Shell::load(Some(&dir));
        shell.edit_prices(|prices| customize(prices, "shell-test-a", Some(PRICE))).unwrap();
        assert!(shell.edit_prices(|prices| customize(prices, "a b", Some(PRICE))).is_err());
        set_custom_prices(Prices::new());
        assert_eq!(Shell::load(Some(&dir)).prefs().prices.get("shell-test-a"), Some(&PRICE));
        assert!(listed("shell-test-a"), "loading the preferences applies them");

        // The folder to save in is a file, so writing fails.
        let blocked = dir.join("blocked");
        std::fs::write(&blocked, "").unwrap();
        let shell = Shell::load(Some(&blocked));
        assert!(shell.edit_prices(|prices| customize(prices, "shell-test-b", Some(PRICE))).is_err());
        assert!(shell.prefs().prices.is_empty() && !listed("shell-test-b"));

        // One broken price line leaves the other preferences alone.
        std::fs::write(
            dir.join("prefs.json"),
            r#"{"disabledAgents": ["codex"], "prices": {"x": {"input": "1"}}}"#,
        )
        .unwrap();
        let prefs = Shell::load(Some(&dir)).prefs();
        assert!(prefs.disabled_agents == ["codex"] && prefs.prices.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn summarizes_sessions_for_the_tray() {
        assert_eq!(tray_summary(&[]), "no sessions");
        assert_eq!(tray_summary(&[IDLE, IDLE]), "2 idle");
        assert_eq!(tray_summary(&[BUSY, IDLE]), "1 working");
        assert_eq!(tray_summary(&[WAITING]), "1 needs input");
        assert_eq!(tray_summary(&[WAITING, WAITING, BUSY, IDLE]), "2 need input · 1 working");
        assert_eq!(tray_summary(&[WAITING, QUIET, BUSY, BUSY]), "1 needs input · 1 quiet · 2 working");
        assert_eq!(tray_summary(&[QUIET, IDLE]), "1 quiet");
    }

    #[test]
    fn picks_the_tray_icon_by_the_most_urgent_session() {
        assert_eq!(tray_state(&[]), TrayState::Idle);
        assert_eq!(tray_state(&[IDLE, ("unknown", None)]), TrayState::Idle);
        assert_eq!(tray_state(&[IDLE, BUSY]), TrayState::Working);
        assert_eq!(tray_state(&[BUSY, WAITING, IDLE]), TrayState::Waiting);
        assert_eq!(tray_state(&[BUSY, QUIET]), TrayState::Waiting);
    }

    #[test]
    fn every_tray_icon_is_a_png_of_its_size_and_only_the_macos_idle_one_is_a_template() {
        const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";
        for state in [TrayState::Idle, TrayState::Working, TrayState::Waiting] {
            for (large, edge) in [(false, 32u32), (true, 64)] {
                for macos in [false, true] {
                    let (png, template) = tray_png(state, large, macos);
                    assert!(png.starts_with(PNG), "{state:?}");
                    // IHDR: width and height, big-endian, right after the signature and the chunk header.
                    assert_eq!(u32::from_be_bytes([png[16], png[17], png[18], png[19]]), edge, "{state:?}");
                    assert_eq!(u32::from_be_bytes([png[20], png[21], png[22], png[23]]), edge, "{state:?}");
                    assert_eq!(template, macos && state == TrayState::Idle);
                }
            }
        }
        assert_ne!(tray_png(TrayState::Idle, false, false).0, tray_png(TrayState::Idle, false, true).0);
        assert_ne!(
            tray_png(TrayState::Working, false, false).0,
            tray_png(TrayState::Waiting, false, false).0
        );
    }

    #[test]
    fn labels_sessions_for_the_tray_menu() {
        assert_eq!(menu_label("api", Some("Fix login")), "api — Fix login");
        assert_eq!(menu_label("api", Some("  ")), "api");
        assert_eq!(menu_label("api", None), "api");
        let long = menu_label("api", Some(&"가".repeat(200)));
        assert_eq!(long.chars().count(), MENU_LABEL_CHARS);
        assert!(long.ends_with('…'));
    }

    #[test]
    fn restores_a_position_only_onto_a_monitor() {
        let monitors = [(0, 0, 1920, 1080), (1920, 0, 2560, 1440)];
        assert!(on_a_monitor(100, 100, &monitors));
        assert!(on_a_monitor(-8, -8, &monitors), "a maximized-like offset still counts");
        assert!(on_a_monitor(3000, 900, &monitors));
        assert!(!on_a_monitor(5000, 100, &monitors), "the second monitor is gone");
        assert!(!on_a_monitor(1900, 1070, &[(0, 0, 1920, 1080)]), "too close to the corner to grab");
        assert!(!on_a_monitor(0, 0, &[]));
    }

    #[test]
    fn every_app_link_is_a_web_link() {
        for link in [Link::Repository, Link::Releases, Link::Issues] {
            assert!(agent_dash_core::is_web_link(&link_url(link)), "{link:?}");
        }
        assert!(link_url(Link::Releases).ends_with("/agent-dash/releases"));
    }

    #[test]
    fn keeps_only_plausible_window_sizes() {
        let place = |width, height| WindowPlace {
            width,
            height,
            x: 0,
            y: 0,
            maximized: false,
        };
        assert!(sane_place(&place(1360.0, 860.0)));
        assert!(!sane_place(&place(10.0, 860.0)) && !sane_place(&place(1360.0, f64::NAN)));
    }
}
