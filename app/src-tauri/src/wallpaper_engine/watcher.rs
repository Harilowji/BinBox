use super::detector::{detect_we_dir, get_config_file};
use super::parser::{parse_active_wallpaper, WeWallpaperInfo};
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, State};

const DEBOUNCE: Duration = Duration::from_millis(160);

#[derive(Default)]
struct Pending {
    due: Option<Instant>,
    force: bool,
    stopped: bool,
}

// One pending deadline per installation, not one sleeping task per notify event.
#[derive(Default)]
struct Refresh {
    pending: Mutex<Pending>,
    wake: Condvar,
}

impl Refresh {
    fn request(&self, force: bool) {
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        pending.force |= force;
        pending.due = Some(Instant::now() + if force { Duration::ZERO } else { DEBOUNCE });
        self.wake.notify_one();
    }

    fn stop(&self) {
        self.pending.lock().unwrap_or_else(|e| e.into_inner()).stopped = true;
        self.wake.notify_one();
    }

    fn run(&self, mut read: impl FnMut() -> Option<WeWallpaperInfo>, emit: impl Fn(&Option<WeWallpaperInfo>)) {
        let mut last = None;
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        while !pending.stopped {
            let Some(due) = pending.due else {
                pending = self.wake.wait(pending).unwrap_or_else(|e| e.into_inner());
                continue;
            };
            let remaining = due.saturating_duration_since(Instant::now());
            if !remaining.is_zero() {
                pending = self.wake.wait_timeout(pending, remaining).unwrap_or_else(|e| e.into_inner()).0;
                continue;
            }
            pending.due = None;
            drop(pending);
            let info = read();
            pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            // A rewrite or a mode switch during extraction supersedes this result.
            if pending.stopped || pending.due.is_some() {
                continue;
            }
            if pending.force || info != last {
                pending.force = false;
                emit(&info);
                last = info;
            }
        }
    }
}

struct Session {
    _watcher: RecommendedWatcher,
    config: PathBuf,
    refresh: Arc<Refresh>,
}

impl Drop for Session {
    fn drop(&mut self) {
        self.refresh.stop();
    }
}

#[derive(Default)]
pub struct WeManager {
    session: Mutex<Option<Session>>,
}

fn touches_config(event: &Event) -> bool {
    matches!(event.kind, EventKind::Modify(_) | EventKind::Create(_) | EventKind::Remove(_))
        && event.paths.iter().any(|p| {
            p.file_name().and_then(|n| n.to_str()).is_some_and(|name| name.eq_ignore_ascii_case("config.json"))
        })
}

fn current(config: &Path, cache: &Path) -> Option<WeWallpaperInfo> {
    parse_active_wallpaper(config, cache).ok().filter(|info| {
        !info.media_path.is_empty() && matches!(info.wallpaper_type.as_str(), "image" | "video" | "scene")
    })
}

impl WeManager {
    pub fn set_active(&self, app: &AppHandle, active: bool) -> Result<(), String> {
        let mut session = self.session.lock().unwrap_or_else(|e| e.into_inner());
        if !active {
            *session = None;
            return Ok(());
        }

        // Failed rescans must also retire the previous installation's watcher.
        let old = session.take();
        let dir = detect_we_dir().ok_or("Wallpaper Engine directory not found on system")?;
        let config = get_config_file(&dir).ok_or("Wallpaper Engine config.json not found")?;
        if let Some(existing) = old.filter(|s| s.config == config) {
            existing.refresh.request(true);
            *session = Some(existing);
            return Ok(());
        }

        let cache = get_cache_dir(app)?;
        let refresh = Arc::new(Refresh::default());
        let events = Arc::clone(&refresh);
        let mut watcher = notify::recommended_watcher(move |result: notify::Result<Event>| {
            if result.as_ref().is_ok_and(touches_config) {
                events.request(false);
            }
        })
        .map_err(|e| e.to_string())?;
        // Watch the directory before the initial read so atomic replacements cannot be missed.
        watcher
            .watch(config.parent().unwrap_or(&dir), RecursiveMode::NonRecursive)
            .map_err(|e| e.to_string())?;
        refresh.request(true);
        let worker = Arc::clone(&refresh);
        let path = config.clone();
        let app = app.clone();
        std::thread::Builder::new()
            .name("wallpaper-refresh".into())
            .spawn(move || {
                worker.run(
                    || current(&path, &cache),
                    |info| {
                        if let Some(wallpaper) = info {
                            let _ = app.emit("tauri://wallpaper-palette-updated", wallpaper);
                        }
                        let _ = app.emit("wallpaper-engine:changed", info);
                    },
                );
            })
            .map_err(|e| e.to_string())?;
        *session = Some(Session { _watcher: watcher, config, refresh });
        Ok(())
    }

    pub fn shutdown(&self) {
        *self.session.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    // A one-shot query is not a notification and must never suppress a later change event.
    pub fn get_current(&self, app: &AppHandle) -> Result<Option<WeWallpaperInfo>, String> {
        let Some(config) = detect_we_dir().and_then(|dir| get_config_file(&dir)) else {
            return Ok(None);
        };
        Ok(current(&config, &get_cache_dir(app)?))
    }
}

fn get_cache_dir(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app.path().app_config_dir().map_err(|e| e.to_string())?.join("assets").join("we_cache"))
}

#[tauri::command]
pub fn we_set_active(
    app: AppHandle,
    state: State<'_, WeManager>,
    active: bool,
) -> Result<(), String> {
    state.set_active(&app, active)
}

#[tauri::command]
pub async fn we_get_current(app: AppHandle) -> Result<Option<WeWallpaperInfo>, String> {
    tauri::async_runtime::spawn_blocking(move || app.state::<WeManager>().get_current(&app))
        .await
        .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use notify::event::{ModifyKind, RenameMode};
    use std::sync::mpsc;

    #[test]
    fn atomic_config_replacements_are_case_insensitive() {
        let rename = Event::new(EventKind::Modify(ModifyKind::Name(RenameMode::Both)))
            .add_path("config.tmp".into());
        assert!(!touches_config(&rename));
        assert!(touches_config(&rename.add_path("CONFIG.JSON".into())));
    }

    #[test]
    fn refresh_coalesces_bursts_and_discards_superseded_or_stopped_reads() {
        let refresh = Refresh::default();
        let (tx, rx) = mpsc::channel();
        std::thread::scope(|scope| {
            refresh.request(true);
            scope.spawn(|| {
                let mut reads = 0;
                refresh.run(
                    || {
                        reads += 1;
                        match reads {
                            1 => {
                                for _ in 0..100 {
                                    refresh.request(false);
                                }
                                refresh.request(true);
                            }
                            2 => return None,
                            3 => refresh.stop(),
                            _ => panic!("unexpected additional parse"),
                        }
                        Some(WeWallpaperInfo {
                            title: None,
                            wallpaper_type: "image".into(),
                            media_path: "stale.png".into(),
                            is_video: false,
                            thumbnail_path: None,
                        })
                    },
                    |info| tx.send(info.clone()).unwrap(),
                );
                assert_eq!(reads, 3);
            });
            let first = rx.recv_timeout(Duration::from_secs(2));
            refresh.request(true);
            assert_eq!(first, Ok(None));
        });
        assert!(rx.try_recv().is_err());
    }
}
