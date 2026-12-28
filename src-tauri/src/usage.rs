//! The usage index runs on its own thread with its own state, so reading gigabytes of transcripts never holds the
//! monitor or delays a snapshot.

use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use agent_dash_core::usage::{ExportFormat, Overview, Query, Report, ToolUses, UsageIndex, local_time, write_export};
use agent_dash_core::{providers, store};
use serde::Serialize;
use tauri::{AppHandle, State};

use crate::{lock, now_ms, shell};

/// Bytes read per lock hold, so a report asked for during the first pass waits for one chunk at most.
const CHUNK: u64 = 24 << 20;
const IDLE: Duration = Duration::from_secs(60);
const SAVE_EVERY: Duration = Duration::from_secs(20);
const TOOL_DAYS: u32 = 30;

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub running: bool,
    pub files_done: usize,
    pub files_total: usize,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub indexed_files: usize,
    pub cache_bytes: u64,
    pub updated_at: Option<u64>,
    pub error: Option<String>,
}

#[derive(Default)]
struct Signal {
    refresh: bool,
    rebuild: bool,
    /// The agent CLIs that are switched off changed.
    hidden: Option<Vec<String>>,
    /// A new Claude Code folder to index instead.
    config: Option<Option<PathBuf>>,
}

pub struct UsageShared {
    index: Mutex<Option<UsageIndex>>,
    progress: Mutex<Progress>,
    signal: Mutex<Signal>,
    wake: Condvar,
    /// The app data folder the caches are kept in.
    data_dir: Option<PathBuf>,
}

pub type UsageState = Arc<UsageShared>;

impl UsageShared {
    pub fn cache_path(&self) -> Option<PathBuf> {
        lock(&self.index).as_ref().map(|index| index.cache_path().to_path_buf())
    }

    /// The index is still reading files it has not read before (at start, or after a rebuild).
    pub fn indexing(&self) -> bool {
        lock(&self.progress).running
    }

    /// The overview now, or `None` before the index is open or while the indexer holds it: the refresh loop asks,
    /// and must not wait for a chunk of transcript to be read.
    pub fn overview(&self) -> Option<Overview> {
        let index = match self.index.try_lock() {
            Ok(index) => index,
            Err(std::sync::TryLockError::Poisoned(poison)) => poison.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => return None,
        };
        index.as_ref().map(|index| index.overview(now_ms(), &local_time))
    }

    pub fn refresh(&self) {
        lock(&self.signal).refresh = true;
        self.wake.notify_all();
    }

    pub fn rebuild(&self) {
        lock(&self.signal).rebuild = true;
        self.wake.notify_all();
    }

    /// Stops reading and reporting the agent CLIs in `ids`, and reads again the ones no longer in it.
    pub fn hide(&self, ids: Vec<String>) {
        lock(&self.signal).hidden = Some(ids);
        self.wake.notify_all();
    }

    pub fn switch(&self, config: Option<PathBuf>) {
        lock(&self.signal).config = Some(config);
        self.wake.notify_all();
    }

    fn fail(&self, message: String) {
        let mut progress = lock(&self.progress);
        progress.running = false;
        progress.error = Some(message);
    }
}

/// Every Claude Code folder gets its own cache file, so switching folders neither mixes nor loses an index.
pub fn cache_name(config: &std::path::Path) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in config.to_string_lossy().bytes() {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("usage-{hash:016x}.json")
}

pub fn spawn(data_dir: Option<PathBuf>, config: Option<PathBuf>, hidden: Vec<String>) -> UsageState {
    let shared = Arc::new(UsageShared {
        index: Mutex::new(None),
        progress: Mutex::new(Progress::default()),
        signal: Mutex::new(Signal::default()),
        wake: Condvar::new(),
        data_dir,
    });
    let worker = shared.clone();
    std::thread::spawn(move || run(&worker, config, hidden));
    shared
}

fn run(shared: &UsageShared, mut config: Option<PathBuf>, mut hidden: Vec<String>) {
    loop {
        if lock(&shared.index).is_none() {
            open(shared, config.as_deref(), &hidden);
        }
        pass(shared);
        let mut signal = lock(&shared.signal);
        if !signal.refresh && !signal.rebuild && signal.config.is_none() && signal.hidden.is_none() {
            signal = shared
                .wake
                .wait_timeout(signal, IDLE)
                .map_or_else(|poison| poison.into_inner().0, |(guard, _)| guard);
        }
        let asked = std::mem::take(&mut *signal);
        drop(signal);
        if let Some(next) = asked.hidden {
            hidden = next;
            if let Some(index) = lock(&shared.index).as_mut() {
                index.set_hidden(hidden.clone());
            }
        }
        if let Some(next) = asked.config {
            config = next;
            *lock(&shared.index) = None;
            *lock(&shared.progress) = Progress::default();
        }
        if asked.rebuild
            && let Some(index) = lock(&shared.index).as_mut()
            && let Err(error) = index.clear()
        {
            shared.fail(format!("Could not reset the usage index: {error}"));
        }
    }
}

fn open(shared: &UsageShared, config: Option<&std::path::Path>, hidden: &[String]) {
    let (Some(config), Some(data_dir)) = (config, shared.data_dir.as_deref()) else {
        shared.fail("Usage is not indexed: the Claude Code folder or the app data folder was not found.".into());
        return;
    };
    match UsageIndex::open_with(config, data_dir.join(cache_name(config)), providers::others()) {
        Ok(mut index) => {
            index.set_hidden(hidden.iter().cloned());
            *lock(&shared.index) = Some(index);
        }
        Err(error) => shared.fail(error),
    }
}

/// Reads everything new, one chunk per lock hold, and publishes the progress as it goes.
fn pass(shared: &UsageShared) {
    let Some(pending) = lock(&shared.index).as_ref().map(UsageIndex::scan) else {
        return;
    };
    {
        let mut progress = lock(&shared.progress);
        progress.running = !pending.is_empty();
        progress.files_done = 0;
        progress.files_total = pending.len();
        progress.bytes_done = 0;
        progress.bytes_total = pending.iter().map(|item| item.bytes).sum();
        progress.error = None;
    }
    let mut saved = Instant::now();
    for item in &pending {
        loop {
            // A file of another tool is read whole: without the lock, so reports and budgets do not wait for it.
            let reader = lock(&shared.index).as_ref().and_then(|index| index.reader(item));
            let foreign = reader.map(|reader| reader.read());
            let Some(result) = lock(&shared.index).as_mut().map(|index| match foreign {
                Some(stats) => Ok(index.ingest_foreign(item, stats)),
                None => index.ingest(item, CHUNK),
            }) else {
                return;
            };
            match result {
                Ok(read) => {
                    lock(&shared.progress).bytes_done += read.bytes;
                    if read.done || read.bytes == 0 {
                        break;
                    }
                }
                Err(error) => {
                    lock(&shared.progress).error = Some(format!("Could not read a session file: {error}"));
                    break;
                }
            }
        }
        lock(&shared.progress).files_done += 1;
        if saved.elapsed() >= SAVE_EVERY {
            saved = Instant::now();
            if let Some(index) = lock(&shared.index).as_mut() {
                let _ = index.save();
            }
        }
    }
    let mut guard = lock(&shared.index);
    let Some(index) = guard.as_mut() else { return };
    let save = index.save();
    let (files, cache) = (index.files(), index.cache_path().to_path_buf());
    drop(guard);
    let mut progress = lock(&shared.progress);
    progress.running = false;
    progress.indexed_files = files;
    progress.cache_bytes = store::size(&cache);
    progress.updated_at = Some(now_ms());
    if let Err(error) = save {
        progress.error = Some(format!("Could not save the usage index: {error}"));
    }
}

async fn with_index<T: Send + 'static>(
    shared: State<'_, UsageState>,
    job: impl FnOnce(&UsageIndex) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let shared = shared.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let guard = lock(&shared.index);
        match guard.as_ref() {
            Some(index) => job(index),
            None => Err(lock(&shared.progress)
                .error
                .clone()
                .unwrap_or_else(|| "The usage index is still starting.".into())),
        }
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub fn usage_progress(shared: State<'_, UsageState>) -> Progress {
    lock(&shared.progress).clone()
}

#[tauri::command]
pub async fn usage_overview(shared: State<'_, UsageState>) -> Result<Overview, String> {
    with_index(shared, |index| Ok(index.overview(now_ms(), &local_time))).await
}

#[tauri::command]
pub async fn usage_report(shared: State<'_, UsageState>, query: Query) -> Result<Report, String> {
    with_index(shared, move |index| index.report(&query, &local_time)).await
}

#[tauri::command]
pub async fn usage_export(shared: State<'_, UsageState>, query: Query, format: ExportFormat) -> Result<String, String> {
    with_index(shared, move |index| index.export(&query, format, &local_time)).await
}

/// Asks where to save in a native dialog opened from Rust, so the UI never names a path. `false` when cancelled.
#[tauri::command]
pub async fn usage_export_save(app: AppHandle, shared: State<'_, UsageState>, query: Query, format: ExportFormat) -> Result<bool, String> {
    let text = with_index(shared, move |index| index.export(&query, format, &local_time)).await?;
    tauri::async_runtime::spawn_blocking(move || {
        let extension = match format {
            ExportFormat::Csv => "csv",
            ExportFormat::Json => "json",
        };
        let Some(path) = shell::save_dialog(&app, &format!("agent-dash-usage.{extension}"), extension) else {
            return Ok(false);
        };
        write_export(&path, &text).map_err(|error| format!("Could not write {}: {error}", path.display()))?;
        Ok(true)
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub fn usage_refresh(shared: State<'_, UsageState>) {
    shared.refresh();
}

#[tauri::command]
pub fn usage_rebuild(shared: State<'_, UsageState>) {
    shared.rebuild();
}

#[tauri::command]
pub async fn usage_tool_uses(shared: State<'_, UsageState>) -> Result<Vec<ToolUses>, String> {
    with_index(shared, |index| Ok(index.tool_uses(now_ms(), TOOL_DAYS))).await
}

/// Models with recorded tokens but no price, for adding one in the settings.
#[tauri::command]
pub async fn usage_unpriced_models(shared: State<'_, UsageState>) -> Result<Vec<String>, String> {
    with_index(shared, |index| Ok(index.unpriced_models())).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_the_cache_after_the_folder() {
        let a = cache_name(std::path::Path::new("/home/u/.claude"));
        assert_eq!(a, cache_name(std::path::Path::new("/home/u/.claude")));
        assert_ne!(a, cache_name(std::path::Path::new("/home/u/.claude-work")));
        assert!(a.starts_with("usage-") && a.ends_with(".json") && a.len() == "usage-.json".len() + 16);
    }
}
