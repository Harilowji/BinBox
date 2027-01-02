use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, State};

const MAX_WATCHED_PATHS: usize = 128;

#[derive(Clone, Serialize, Deserialize)]
pub struct FileChangedPayload {
    pub path: String,
}

#[derive(Default)]
struct WatcherInner {
    watcher: Option<RecommendedWatcher>,
    watched_paths: HashMap<PathBuf, usize>,
}

pub struct WatcherManager {
    inner: Arc<Mutex<WatcherInner>>,
}

impl Default for WatcherManager {
    fn default() -> Self {
        Self {
            inner: Arc::new(Mutex::new(WatcherInner::default())),
        }
    }
}

/// Best-effort canonicalization that still resolves Windows 8.3 short names (e.g. `RUNNER~1`)
/// and symlinked parent directories even after the target file or parent directory was deleted.
fn canonicalize_best_effort(path: &Path) -> PathBuf {
    if let Ok(canon) = path.canonicalize() {
        return canon;
    }
    let mut missing_tail = Vec::new();
    let mut cursor = path;
    while let Some(parent) = cursor.parent() {
        if let Some(name) = cursor.file_name() {
            missing_tail.push(name.to_os_string());
        }
        if let Ok(mut base) = parent.canonicalize() {
            for part in missing_tail.into_iter().rev() {
                base.push(part);
            }
            return base;
        }
        cursor = parent;
    }
    path.to_path_buf()
}

fn normalize_path_key(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let stripped = raw.strip_prefix(r"\\?\").unwrap_or(&raw);
    let unified = stripped.replace('/', "\\");
    #[cfg(target_os = "windows")]
    {
        unified.to_ascii_lowercase()
    }
    #[cfg(not(target_os = "windows"))]
    {
        unified
    }
}

impl WatcherManager {
    fn ensure_watcher_locked(inner: &mut WatcherInner, app: AppHandle) -> Result<(), String> {
        if inner.watcher.is_none() {
            let app_clone = app.clone();
            let watcher = notify::recommended_watcher(move |res: notify::Result<Event>| {
                if let Ok(event) = res {
                    match event.kind {
                        EventKind::Modify(_) | EventKind::Create(_) => {
                            for path in event.paths {
                                let path_str = path.to_string_lossy().to_string();
                                let clean = path_str
                                    .strip_prefix(r"\\?\")
                                    .unwrap_or(&path_str)
                                    .to_string();
                                let _ = app_clone.emit(
                                    "preview:file-changed",
                                    FileChangedPayload { path: clean },
                                );
                            }
                        }
                        _ => {}
                    }
                }
            })
            .map_err(|e| e.to_string())?;

            inner.watcher = Some(watcher);
        }
        Ok(())
    }

    pub fn watch(&self, app: AppHandle, path: &str) -> Result<(), String> {
        let safe_path = crate::fs_cmd::validate_reveal_target(path)?;
        let p = Path::new(&safe_path).canonicalize().map_err(|e| e.to_string())?;
        let cleaned = p.to_string_lossy();
        let cleaned_path = cleaned
            .strip_prefix(r"\\?\UNC\")
            .map(|unc| format!(r"\\{unc}"))
            .unwrap_or_else(|| cleaned.strip_prefix(r"\\?\").unwrap_or(&cleaned).to_string());
        crate::fs_cmd::validate_reveal_target(&cleaned_path)?;

        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(references) = inner.watched_paths.get_mut(&p) {
            *references = references.saturating_add(1);
            return Ok(());
        }
        if inner.watched_paths.len() >= MAX_WATCHED_PATHS {
            return Err(format!("Maximum watched files limit ({MAX_WATCHED_PATHS}) reached"));
        }

        Self::ensure_watcher_locked(&mut inner, app)?;

        if let Some(ref mut watcher) = inner.watcher {
            if let Err(e) = watcher.watch(&p, RecursiveMode::NonRecursive) {
                if inner.watched_paths.is_empty() {
                    inner.watcher = None;
                }
                return Err(e.to_string());
            }
            inner.watched_paths.insert(p, 1);
        }
        Ok(())
    }

    /// Unwatch a file by path, safely cleaning up reference counts even if the file was
    /// deleted from disk before `unwatch_file` ran (when `canonicalize()` would fail).
    pub fn unwatch(&self, path: &str) -> Result<(), String> {
        let safe_path = crate::fs_cmd::validate_reveal_target(path)?;
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let resolved = match Path::new(&safe_path).canonicalize() {
            Ok(canon) => Some(canon),
            Err(_) => {
                let best = canonicalize_best_effort(Path::new(&safe_path));
                let target_key = normalize_path_key(&best);
                inner
                    .watched_paths
                    .keys()
                    .find(|existing| normalize_path_key(existing) == target_key)
                    .cloned()
            }
        };

        let Some(p) = resolved else {
            return Ok(());
        };

        let should_unwatch = match inner.watched_paths.get_mut(&p) {
            Some(references) if *references > 1 => {
                *references -= 1;
                false
            }
            Some(_) => {
                inner.watched_paths.remove(&p);
                true
            }
            None => false,
        };
        let no_paths_left = inner.watched_paths.is_empty();
        if should_unwatch {
            if let Some(ref mut watcher) = inner.watcher {
                let _ = watcher.unwatch(&p);
            }
            // notify owns an OS watcher thread. Drop it after the final preview closes;
            // ensure_watcher_locked recreates it transparently the next time a file is opened.
            if no_paths_left {
                inner.watcher = None;
            }
        }
        Ok(())
    }

    /// Giải phóng OS watcher thread sạch sẽ khi thoát ứng dụng.
    pub fn shutdown(&self) {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.watched_paths.clear();
        inner.watcher = None;
    }

    #[cfg(test)]
    fn watch_raw_for_test(&self, path: PathBuf) {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        *inner.watched_paths.entry(path).or_insert(0) += 1;
    }

    pub fn watched_count(&self) -> usize {
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.watched_paths.len()
    }
}

#[tauri::command]
pub fn watch_file(
    app: AppHandle,
    state: State<'_, WatcherManager>,
    path: String,
) -> Result<(), String> {
    state.watch(app, &path)
}

#[tauri::command]
pub fn unwatch_file(
    state: State<'_, WatcherManager>,
    path: String,
) -> Result<(), String> {
    state.unwatch(&path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn unwatch_cleans_up_entry_even_after_watched_file_is_deleted() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("binbox_watcher_test_{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("ephemeral.md");
        fs::write(&file, "temp").unwrap();
        let canon = file.canonicalize().unwrap();

        let mgr = WatcherManager::default();
        mgr.watch_raw_for_test(canon.clone());
        mgr.watch_raw_for_test(canon);
        assert_eq!(mgr.watched_count(), 1);

        // Delete the file before unwatch runs (so canonicalize() fails)
        fs::remove_file(&file).unwrap();

        mgr.unwatch(&file.to_string_lossy()).unwrap();
        assert_eq!(mgr.watched_count(), 1, "refcount should decrement from 2 to 1");

        mgr.unwatch(&file.to_string_lossy()).unwrap();
        assert_eq!(
            mgr.watched_count(),
            0,
            "final unwatch must remove deleted file entry instead of leaking watcher"
        );

        let _ = fs::remove_dir_all(&dir);
    }
}
