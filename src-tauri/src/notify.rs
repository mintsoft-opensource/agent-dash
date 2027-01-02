//! Desktop notifications, decided in Rust on the refresh loop so they keep coming while the window is hidden. A click
//! on a notification about a session shows the window with that session picked.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicI32, Ordering};
use std::time::{Duration, Instant};

use agent_dash_core::notify::{self, BudgetLine, Level, LimitLine, Notice, NotifyPrefs, Watcher};
use agent_dash_core::{Snapshot, providers};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_notification::NotificationExt;

use crate::shell::{self, ShellState};
use crate::usage::UsageState;
use crate::{AppState, lock, now_ms};

/// How often the budgets are checked against the usage index; it is read again every minute at most anyway.
const BUDGET_EVERY: Duration = Duration::from_secs(30);
/// Notifications whose session is remembered for a click.
const REMEMBERED: usize = 64;

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BudgetStatus {
    pub lines: Vec<BudgetLine>,
    pub level: Option<Level>,
    /// The plan limits the CLIs last reported.
    pub limits: Vec<LimitLine>,
}

pub struct Notifier {
    prefs: Mutex<NotifyPrefs>,
    watcher: Mutex<Watcher>,
    budget: Mutex<(Option<Instant>, BudgetStatus)>,
    /// Notification id → session key, newest last.
    sent: Mutex<VecDeque<(i32, String)>>,
    next_id: AtomicI32,
}

impl Notifier {
    pub fn new(prefs: NotifyPrefs) -> Self {
        Notifier {
            prefs: Mutex::new(prefs),
            watcher: Mutex::new(Watcher::new()),
            budget: Mutex::new((None, BudgetStatus::default())),
            sent: Mutex::new(VecDeque::new()),
            next_id: AtomicI32::new(1),
        }
    }

    fn session_of(&self, id: i32) -> Option<String> {
        lock(&self.sent).iter().find(|(sent, _)| *sent == id).map(|(_, key)| key.clone())
    }
}

/// Listens for clicks on the app's notifications.
pub fn listen(app: &AppHandle) {
    let handle = app.clone();
    let _ = app.notification().on_action(move |performed| {
        if performed.action_id() != "tap" {
            return;
        }
        shell::show_window(&handle);
        let key = performed
            .notification()
            .and_then(|notification| handle.state::<Notifier>().session_of(notification.id()));
        if let Some(key) = key.filter(|key| !key.is_empty()) {
            let _ = handle.emit("select-session", key);
        }
    });
}

/// One look at a snapshot: sends what changed, and every [`BUDGET_EVERY`] checks the budgets.
pub fn on_snapshot(app: &AppHandle, snapshot: &Snapshot) {
    let (Some(notifier), Some(shell)) = (app.try_state::<Notifier>(), app.try_state::<ShellState>()) else {
        return;
    };
    let prefs = lock(&notifier.prefs).clone();
    let mut notices = lock(&notifier.watcher).sessions(&snapshot.sessions, snapshot.at, &prefs);
    let now = now_ms();
    let (_, minutes) = notify::local_clock(now);
    let muted = notify::muted(&prefs, now, minutes, shell.paused_until());
    // While the index is still filling, spend only goes up as files are read: no budget is reported until it is done.
    let indexing = app.try_state::<UsageState>().is_none_or(|usage| usage.indexing());
    if let Some(status) = check_budgets(app, &notifier, &prefs, false)
        && !indexing
    {
        let mut watcher = lock(&notifier.watcher);
        notices.extend(watcher.budgets(&status.lines, muted));
        notices.extend(watcher.limits(&status.limits, muted));
    }
    let notices = notify::wanted(notices, &prefs);
    if notices.is_empty() || muted {
        return;
    }
    for notice in &notices {
        send(app, &notifier, notice);
    }
    let _ = app.emit("notified", notices.len());
}

/// The budgets now, when it is time to look (or `force`), or `None`. A change is sent to the page as `budget`.
fn check_budgets(app: &AppHandle, notifier: &Notifier, prefs: &NotifyPrefs, force: bool) -> Option<BudgetStatus> {
    {
        let budget = lock(&notifier.budget);
        if !force && budget.0.is_some_and(|at| at.elapsed() < BUDGET_EVERY) {
            return None;
        }
    }
    let usage = app.try_state::<UsageState>()?;
    let overview = usage.overview()?;
    let now = now_ms();
    let (day, _) = notify::local_clock(now);
    let lines = notify::budget_lines(&overview, prefs, &day);
    let status = BudgetStatus {
        level: (!lines.is_empty()).then(|| notify::worst_level(&lines)),
        lines,
        limits: notify::limit_lines(&overview.limits, prefs, now),
    };
    let mut budget = lock(&notifier.budget);
    let changed = budget.1 != status;
    *budget = (Some(Instant::now()), status.clone());
    drop(budget);
    if changed {
        let _ = app.emit("budget", &status);
    }
    Some(status)
}

fn send(app: &AppHandle, notifier: &Notifier, notice: &Notice) {
    let id = notifier.next_id.fetch_add(1, Ordering::Relaxed);
    {
        let mut sent = lock(&notifier.sent);
        sent.push_back((id, notice.key.clone()));
        while sent.len() > REMEMBERED {
            sent.pop_front();
        }
    }
    let _ = app.notification().builder().id(id).title(&notice.title).body(&notice.body).show();
}

/// Takes the page's notification and budget settings, checks them, keeps them in the preferences and uses them from
/// the next snapshot on. Returns them as they are kept (amounts rounded to cents).
#[tauri::command]
pub async fn set_notify_prefs(app: AppHandle, prefs: NotifyPrefs) -> Result<NotifyPrefs, String> {
    let prefs = prefs.checked(&providers::ids())?;
    tauri::async_runtime::spawn_blocking(move || {
        let notifier = app.state::<Notifier>();
        // In use right away; kept for the next start only if prefs.json can be written.
        let changed = *lock(&notifier.prefs) != prefs;
        *lock(&notifier.prefs) = prefs.clone();
        lock(&app.state::<AppState>()).set_quiet_minutes(prefs.quiet_minutes);
        if changed {
            check_budgets(&app, &notifier, &prefs, true);
        }
        app.state::<ShellState>().set_notify(prefs.clone())?;
        Ok(prefs)
    })
    .await
    .map_err(|error| error.to_string())?
}

/// The budgets that are set, with what was spent against them.
#[tauri::command]
pub async fn budget_status(app: AppHandle) -> Result<BudgetStatus, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let notifier = app.state::<Notifier>();
        let prefs = lock(&notifier.prefs).clone();
        check_budgets(&app, &notifier, &prefs, false).unwrap_or_else(|| lock(&notifier.budget).1.clone())
    })
    .await
    .map_err(|error| error.to_string())
}
