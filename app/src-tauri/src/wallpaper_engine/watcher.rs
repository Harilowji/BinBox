use super::detector::{detect_we_dir, get_config_file};
use super::parser::{parse_active_wallpaper, WeWallpaperInfo};
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager, State};

pub struct WeManager {
    watcher: Arc<Mutex<Option<RecommendedWatcher>>>,
    is_active: Arc<AtomicBool>,
    last_info: Arc<Mutex<Option<WeWallpaperInfo>>>,
    debounce_gen: Arc<AtomicU64>,
}

impl Default for WeManager {
    fn default() -> Self {
        Self {
            watcher: Arc::new(Mutex::new(None)),
            is_active: Arc::new(AtomicBool::new(false)),
            last_info: Arc::new(Mutex::new(None)),
            debounce_gen: Arc::new(AtomicU64::new(0)),
        }
    }
}

impl WeManager {
    /// Bật hoặc tắt tiến trình giám sát Wallpaper Engine.
    /// Khi tắt (active == false), watcher OS bị drop ngay lập tức, trả lại 0.0% CPU.
    pub fn set_active(&self, app: &AppHandle, active: bool) -> Result<(), String> {
        if !active {
            self.is_active.store(false, Ordering::SeqCst);
            let mut w_lock = self.watcher.lock().map_err(|e| e.to_string())?;
            *w_lock = None;
            return Ok(());
        }

        self.is_active.store(true, Ordering::SeqCst);

        let Some(we_dir) = detect_we_dir() else {
            return Err("Wallpaper Engine directory not found on system".to_string());
        };

        let Some(config_path) = get_config_file(&we_dir) else {
            return Err("Wallpaper Engine config.json not found".to_string());
        };

        let cache_dir = get_cache_dir(app)?;

        // 1. Phân tích trạng thái hiện tại ngay lập tức qua spawn_blocking
        let app_handle = app.clone();
        let cfg_clone = config_path.clone();
        let cache_clone = cache_dir.clone();
        let last_info = Arc::clone(&self.last_info);
        let is_active_init = Arc::clone(&self.is_active);

        tauri::async_runtime::spawn_blocking(move || {
            if !is_active_init.load(Ordering::SeqCst) {
                return;
            }
            if let Ok(info) = parse_active_wallpaper(&cfg_clone, &cache_clone) {
                if !is_active_init.load(Ordering::SeqCst) {
                    return;
                }
                {
                    let mut info_lock = last_info.lock().unwrap_or_else(|e| e.into_inner());
                    *info_lock = Some(info.clone());
                }
                let _ = app_handle.emit("tauri://wallpaper-palette-updated", &info);
                let _ = app_handle.emit("wallpaper-engine:changed", &info);
            }
        });

        // 2. Thiết lập watcher bằng notify
        let mut w_lock = self.watcher.lock().unwrap_or_else(|e| e.into_inner());
        if w_lock.is_none() {
            let app_handle = app.clone();
            let is_active = Arc::clone(&self.is_active);
            let debounce_gen = Arc::clone(&self.debounce_gen);
            let last_info = Arc::clone(&self.last_info);
            let cfg_clone = config_path.clone();
            let cache_clone = cache_dir.clone();

            let target_file_name = config_path
                .file_name()
                .map(|n| n.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_else(|| "config.json".to_string());

            let watcher = notify::recommended_watcher(move |res: notify::Result<Event>| {
                if !is_active.load(Ordering::SeqCst) {
                    return;
                }

                if let Ok(event) = res {
                    match event.kind {
                        EventKind::Modify(_) | EventKind::Create(_) => {
                            let touches_config = event.paths.iter().any(|p| {
                                p.file_name()
                                    .map(|n| {
                                        n.to_string_lossy().to_ascii_lowercase()
                                            == target_file_name
                                    })
                                    .unwrap_or(false)
                            });

                            if touches_config {
                                // Trailing-edge debounce 160ms: mọi lần ghi liên tiếp đẩy lùi
                                // hẹn giờ, đảm bảo luôn đọc được bản ghi cuối cùng của WE.
                                let my_gen = debounce_gen.fetch_add(1, Ordering::SeqCst) + 1;
                                let debounce_check = Arc::clone(&debounce_gen);
                                let app_cloned = app_handle.clone();
                                let cfg_cloned = cfg_clone.clone();
                                let cache_cloned = cache_clone.clone();
                                let last_info_cloned = Arc::clone(&last_info);
                                let is_active_cloned = Arc::clone(&is_active);

                                tauri::async_runtime::spawn_blocking(move || {
                                    std::thread::sleep(std::time::Duration::from_millis(160));
                                    if !is_active_cloned.load(Ordering::SeqCst)
                                        || debounce_check.load(Ordering::SeqCst) != my_gen
                                    {
                                        return;
                                    }

                                    if let Ok(new_info) =
                                        parse_active_wallpaper(&cfg_cloned, &cache_cloned)
                                    {
                                        if !is_active_cloned.load(Ordering::SeqCst) {
                                            return;
                                        }
                                        let changed = {
                                            let mut info_lock = last_info_cloned
                                                .lock()
                                                .unwrap_or_else(|e| e.into_inner());
                                            let is_diff = match &*info_lock {
                                                Some(old) => old != &new_info,
                                                None => true,
                                            };
                                            if is_diff {
                                                *info_lock = Some(new_info.clone());
                                            }
                                            is_diff
                                        };

                                        if changed {
                                            let _ = app_cloned.emit(
                                                "tauri://wallpaper-palette-updated",
                                                &new_info,
                                            );
                                            let _ = app_cloned
                                                .emit("wallpaper-engine:changed", &new_info);
                                        }
                                    }
                                });
                            }
                        }
                        _ => {}
                    }
                }
            })
            .map_err(|e| e.to_string())?;

            let mut watcher = watcher;
            // Giám sát thư mục cha của config.json
            let watch_target = config_path.parent().unwrap_or(&config_path);
            watcher
                .watch(watch_target, RecursiveMode::NonRecursive)
                .map_err(|e| e.to_string())?;

            *w_lock = Some(watcher);
        }

        Ok(())
    }

    /// Dừng hẳn watcher OS khi thoát ứng dụng.
    pub fn shutdown(&self) {
        self.is_active.store(false, Ordering::SeqCst);
        let mut w_lock = self.watcher.lock().unwrap_or_else(|e| e.into_inner());
        *w_lock = None;
    }

    /// Lấy thông tin wallpaper hiện tại
    pub fn get_current(&self, app: &AppHandle) -> Result<Option<WeWallpaperInfo>, String> {
        let Some(we_dir) = detect_we_dir() else {
            if let Ok(mut lock) = self.last_info.lock() {
                *lock = None;
            }
            return Ok(None);
        };
        let Some(config_path) = get_config_file(&we_dir) else {
            if let Ok(mut lock) = self.last_info.lock() {
                *lock = None;
            }
            return Ok(None);
        };

        let cache_dir = get_cache_dir(app)?;
        let info = parse_active_wallpaper(&config_path, &cache_dir).ok();
        let mut lock = self.last_info.lock().map_err(|e| e.to_string())?;
        *lock = info.clone();

        Ok(info)
    }
}

fn get_cache_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_config_dir()
        .map_err(|e| e.to_string())?
        .join("assets")
        .join("we_cache");
    let _ = std::fs::create_dir_all(&dir);
    Ok(dir)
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
pub async fn we_get_current(
    app: AppHandle,
    state: State<'_, WeManager>,
) -> Result<Option<WeWallpaperInfo>, String> {
    let last_info = Arc::clone(&state.last_info);
    tauri::async_runtime::spawn_blocking(move || {
        let Some(we_dir) = detect_we_dir() else {
            if let Ok(mut lock) = last_info.lock() {
                *lock = None;
            }
            return Ok(None);
        };
        let Some(config_path) = get_config_file(&we_dir) else {
            if let Ok(mut lock) = last_info.lock() {
                *lock = None;
            }
            return Ok(None);
        };

        let cache_dir = get_cache_dir(&app)?;
        let info = parse_active_wallpaper(&config_path, &cache_dir).ok();
        let mut lock = last_info.lock().map_err(|e| e.to_string())?;
        *lock = info.clone();
        Ok(info)
    })
    .await
    .map_err(|e| e.to_string())?
}
