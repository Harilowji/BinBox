pub mod ai_proxy;
mod audio;
pub mod browser;
pub mod fs_cmd;
pub mod pty;
pub mod storage;
mod system;
mod wallpaper;
pub mod wallpaper_engine;
pub mod watcher;
pub mod window_cmd;

#[cfg(all(test, target_os = "windows", target_env = "gnu"))]
#[link(name = "resource", kind = "static", modifiers = "+whole-archive")]
extern "C" {}

use pty::session::SessionId;
use pty::PtyManager;
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::{Manager, State};
use watcher::WatcherManager;

/// Gom output PTY trong khoảng này rồi mới đẩy qua Channel.
/// 12 ms ≈ một khung hình ở 60–120 Hz; nhỏ hơn thì tốn IPC mà mắt không thấy khác.
const FLUSH_MS: u64 = 12;

#[tauri::command]
async fn pty_spawn(
    app: tauri::AppHandle,
    mgr: State<'_, PtyManager>,
    shell: Option<String>,
    cwd: Option<String>,
    rows: u16,
    cols: u16,
    on_data: Channel<InvokeResponseBody>,
) -> Result<SessionId, String> {
    let id = mgr
        .spawn(shell, cwd, rows, cols, on_data, FLUSH_MS)
        .map_err(|e| e.to_string())?;

    // Only write spawn trace logs when explicitly enabled via NONAME_PTY_LOG so normal
    // production runs do not append unbounded log files to %TEMP%.
    if let Ok(log_path) = std::env::var("NONAME_PTY_LOG") {
        if !log_path.trim().is_empty() {
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&log_path) {
                use std::io::Write;
                let _ = writeln!(f, "spawned id={id} rows={rows} cols={cols}");
            }
        }
    }

    // Hook đo đạc: chỉ bật trong bản debug khi có biến môi trường và chỉ chạy trên session đầu tiên.
    #[cfg(debug_assertions)]
    if id == 0 {
        if let Ok(cmd) = std::env::var("NONAME_BOOT_CMD") {
            let handle = app.clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(3500));
                if let Some(mgr) = handle.try_state::<PtyManager>() {
                    let _ = mgr.write(id, cmd.as_bytes());
                    let _ = mgr.write(id, b"\r\n");
                }
            });
        }
    }
    #[cfg(not(debug_assertions))]
    let _ = app;

    Ok(id)
}

#[tauri::command]
fn pty_write(mgr: State<'_, PtyManager>, session_id: SessionId, data: Vec<u8>) -> Result<(), String> {
    mgr.write(session_id, &data).map_err(|e| e.to_string())
}

#[tauri::command]
fn pty_resize(
    mgr: State<'_, PtyManager>,
    session_id: SessionId,
    rows: u16,
    cols: u16,
) -> Result<(), String> {
    mgr.resize(session_id, rows, cols).map_err(|e| e.to_string())
}

/// Frontend gọi sau khi xterm đã ghi xong chunk — nhả cửa sổ trượt ra.
#[tauri::command]
fn pty_ack(mgr: State<'_, PtyManager>, session_id: SessionId, count: usize) {
    mgr.ack(session_id, count);
}

#[tauri::command]
fn pty_kill(mgr: State<'_, PtyManager>, session_id: SessionId) {
    mgr.kill(session_id);
}


/// Số panel mở sẵn lúc khởi động. Hook đo đạc cho D4/D5; mặc định 1 nên chạy thường không đổi gì.
#[tauri::command]
fn boot_panels() -> u32 {
    std::env::var("NONAME_PANELS")
        .ok()
        .and_then(|v| v.parse().ok())
        .filter(|n| (1..=16).contains(n))
        .unwrap_or(1)
}

/// Hook đo đạc cho E2–E5: mở file preview lúc khởi động nếu có biến môi trường NONAME_PREVIEW_FILE.
#[tauri::command]
fn boot_preview() -> Option<String> {
    std::env::var("NONAME_PREVIEW_FILE").ok().filter(|s| !s.is_empty())
}

/// Hook đo đạc, anh em với `NONAME_BOOT_CMD`: frontend báo màu nó vừa sinh ra.
/// Không có biến môi trường thì đây là no-op, nên không tốn gì lúc chạy bình thường.
#[tauri::command]
fn theme_report(app: tauri::AppHandle, report: serde_json::Value) {
    let Ok(path) = std::env::var("NONAME_THEME_DUMP") else {
        return;
    };
    let text = serde_json::to_string_pretty(&report).unwrap_or_default();
    let _ = std::fs::write(&path, text);
    if std::env::var("NONAME_THEME_EXIT").is_ok() {
        app.exit(0);
    }
}

const MAX_FRONTEND_ERROR_BYTES: usize = 4096;
const MAX_FRONTEND_LOG_BYTES: u64 = 512 * 1024;

/// Ghi lỗi runtime của frontend ra đĩa (giới hạn dung lượng để không phình `%TEMP%`).
#[tauri::command]
fn frontend_error(app: tauri::AppHandle, message: String) {
    use std::io::Write;
    let safe_msg: String = message
        .chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .take(MAX_FRONTEND_ERROR_BYTES)
        .collect();
    let dir = app
        .path()
        .app_log_dir()
        .or_else(|_| app.path().app_config_dir())
        .unwrap_or_else(|_| std::env::temp_dir());
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("frontend_error.log");
    let truncate = std::fs::metadata(&path)
        .map(|m| m.len() >= MAX_FRONTEND_LOG_BYTES)
        .unwrap_or(false);
    let mut opts = std::fs::OpenOptions::new();
    opts.create(true).write(true);
    if truncate {
        opts.truncate(true);
    } else {
        opts.append(true);
    }
    if let Ok(mut f) = opts.open(&path) {
        let _ = writeln!(f, "{safe_msg}");
    }
}

#[tauri::command]
fn pty_alive(mgr: State<'_, PtyManager>, session_id: SessionId) -> bool {
    mgr.is_alive(session_id)
}

#[tauri::command]
fn app_window_set_vibrancy(
    window: tauri::Window,
    enabled: bool,
    dark: Option<bool>,
) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        let is_dark = dark.unwrap_or(true);
        if enabled {
            if window_vibrancy::apply_mica(&window, Some(is_dark)).is_err() {
                let tint = if is_dark {
                    (16, 18, 24, 120)
                } else {
                    (244, 246, 250, 140)
                };
                let _ = window_vibrancy::apply_acrylic(&window, Some(tint));
            }
        } else {
            let _ = window_vibrancy::clear_mica(&window);
            let _ = window_vibrancy::clear_acrylic(&window);
        }
    }
    #[cfg(not(target_os = "windows"))]
    let _ = (window, enabled, dark);
    Ok(())
}

/// Báo WebView2 ưu tiên thu hồi cache khi cửa sổ mất focus. Đây là mức mục tiêu native,
/// không suspend JavaScript nên terminal vẫn đọc output và ACK luồng PTY bình thường.
#[cfg(target_os = "windows")]
fn set_webview_window_memory_target(webview: &tauri::WebviewWindow, low: bool) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2_19, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
    };
    use windows::core::Interface;

    let _ = webview.with_webview(move |platform| {
        let Ok(core) = (unsafe { platform.controller().CoreWebView2() }) else {
            return;
        };
        let Ok(core_v19) = core.cast::<ICoreWebView2_19>() else {
            return;
        };
        let target = if low {
            COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
        } else {
            COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
        };
        let _ = unsafe { core_v19.SetMemoryUsageTargetLevel(target) };
    });
}

/// Đồng bộ mục tiêu bộ nhớ WebView2 trên toàn app (`main` + toàn bộ `browser-*` overlay):
/// - Khi người dùng bấm sang cửa sổ ứng dụng khác hoặc thu nhỏ BinBox: hạ cả `main` lẫn
///   mọi overlay `browser-*` xuống `LOW`.
/// - Khi người dùng chuyển focus giữa `main` và một `browser-*` của chính BinBox: giữ
///   `main` và các overlay đang hiển thị ở `NORMAL` (overlay đang ẩn luôn giữ `LOW`).
#[cfg(target_os = "windows")]
fn sync_app_memory_targets(
    app: &tauri::AppHandle,
    trigger_label: &str,
    trigger_focused: bool,
) {
    let windows = app.webview_windows();
    let main_minimized = windows
        .get("main")
        .and_then(|w| w.is_minimized().ok())
        .unwrap_or(false);
    let any_focused = !main_minimized
        && (trigger_focused
            || windows.iter().any(|(label, w)| {
                label != trigger_label && w.is_focused().unwrap_or(false)
            }));

    for (label, webview) in windows {
        if label == "main" {
            set_webview_window_memory_target(&webview, !any_focused);
        } else if label.starts_with("browser-") {
            let visible = webview.is_visible().unwrap_or(false);
            let low = !any_focused || !visible;
            set_webview_window_memory_target(&webview, low);
        }
    }
}

/// Chặn các browser accelerator mà WebView2 xử lý trước DOM. Nếu chỉ nghe `keydown`
/// trong React thì F5/F11 vẫn lọt khi focus nằm trong iframe khác origin, còn F12 có thể
/// mở inspector trước khi frontend kịp huỷ sự kiện.
#[cfg(target_os = "windows")]
fn install_webview_shortcuts(window: &tauri::WebviewWindow) {
    use tauri::Emitter;
    use webview2_com::AcceleratorKeyPressedEventHandler;
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN, COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN,
        COREWEBVIEW2_PHYSICAL_KEY_STATUS,
    };

    let event_window = window.clone();
    let _ = window.with_webview(move |platform| {
        let controller = platform.controller();

        // Wry already defaults this to false in release builds. Set it explicitly here so
        // a future feature/config change cannot accidentally expose production DevTools.
        #[cfg(not(debug_assertions))]
        if let Ok(core) = unsafe { controller.CoreWebView2() } {
            if let Ok(settings) = unsafe { core.Settings() } {
                let _ = unsafe { settings.SetAreDevToolsEnabled(false) };
            }
        }

        let handler = AcceleratorKeyPressedEventHandler::create(Box::new(move |_sender, args| {
            let Some(args) = args else {
                return Ok(());
            };

            let mut kind = COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN;
            unsafe { args.KeyEventKind(&mut kind)? };
            if kind != COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN
                && kind != COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN
            {
                return Ok(());
            }

            let mut status = COREWEBVIEW2_PHYSICAL_KEY_STATUS::default();
            unsafe { args.PhysicalKeyStatus(&mut status)? };
            if status.WasKeyDown.as_bool() {
                return Ok(());
            }

            let mut key = 0_u32;
            unsafe { args.VirtualKey(&mut key)? };
            let action = match key {
                0x74 => Some("reload-web"),        // VK_F5
                0x7A => Some("toggle-fullscreen"), // VK_F11
                _ => None,
            };

            if let Some(action) = action {
                unsafe { args.SetHandled(true)? };
                let _ = event_window.emit("app-shortcut", action);
                return Ok(());
            }

            // Debug builds keep F12 available to developers. The shipped executable both
            // disables DevTools above and consumes the accelerator itself as defence-in-depth.
            #[cfg(not(debug_assertions))]
            if key == 0x7B {
                // VK_F12
                unsafe { args.SetHandled(true)? };
            }

            #[cfg(not(target_os = "windows"))]
    let _ = (window, enabled, dark);
    Ok(())
        }));

        let mut token = 0;
        let _ = unsafe { controller.add_AcceleratorKeyPressed(&handler, &mut token) };
    });
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_process::init())
        .manage(PtyManager::default())
        .manage(WatcherManager::default())
        .manage(browser::BrowserRegistry::default())
        .manage(wallpaper_engine::WeManager::default())
        .manage(ai_proxy::AiStreamRegistry::default())
        .setup(|app| {
            #[cfg(desktop)]
            {
                app.handle().plugin(tauri_plugin_updater::Builder::new().build())?;
            }
            if let Some(win) = app.get_webview_window("main") {
                #[cfg(target_os = "windows")]
                {
                    install_webview_shortcuts(&win);
                    // Áp dụng Mica / Acrylic blur cho Windows 11/10
                    if window_vibrancy::apply_mica(&win, Some(true)).is_err() {
                        let _ = window_vibrancy::apply_acrylic(&win, Some((16, 18, 24, 120)));
                    }
                }
            }
            #[cfg(not(target_os = "windows"))]
    let _ = (window, enabled, dark);
    Ok(())
        })
        .on_window_event(|window, event| {
            // Browser overlay cũng là cửa sổ top-level, nên mọi nhánh ở đây phải hỏi
            // "cửa sổ nào" trước. Không hỏi thì đóng một panel web sẽ giết sạch PTY, và
            // main window giành focus sẽ hạ mục tiêu bộ nhớ của trang đang hiển thị.
            let is_main = window.label() == "main";
            match event {
                #[cfg(target_os = "windows")]
                tauri::WindowEvent::Focused(focused) => {
                    sync_app_memory_targets(window.app_handle(), window.label(), *focused);
                }
                #[cfg(target_os = "windows")]
                tauri::WindowEvent::Resized(_) => {
                    if is_main && window.is_minimized().unwrap_or(false) {
                        sync_app_memory_targets(window.app_handle(), window.label(), false);
                    }
                }
                // CloseRequested can still be vetoed by an unsaved editor.
                tauri::WindowEvent::Destroyed => {
                    if is_main {
                        // Đóng cửa sổ chính phải dọn sạch đồng bộ toàn bộ PTY + watcher
                        // để không sót tiến trình con (`pwsh.exe`, node/agent...) (tiêu chí B4 / D4).
                        cleanup_app_resources(window.app_handle());
                    } else {
                        browser::forget(window.app_handle(), window.label());
                    }
                }
                _ => {}
            }
        })
        .invoke_handler(tauri::generate_handler![
            pty_spawn,
            pty_write,
            pty_resize,
            pty_ack,
            pty_kill,
            pty_alive,
            frontend_error,
            system::system_info,
            system::system_metrics,
            audio::audio_levels,
            audio::audio_set_active,
            audio::media_set_active,
            audio::now_playing,
            wallpaper::wallpaper_path,
            wallpaper::wallpaper_pick,
            wallpaper::sysfetch_logo_pick,
            theme_report,
            boot_panels,
            boot_preview,
            browser::browser_attach,
            browser::browser_navigate,
            browser::browser_reload,
            browser::browser_go,
            browser::browser_stop,
            browser::browser_state,
            browser::browser_set_memory_target,
            browser::browser_set_shape,
            browser::browser_stats,
            fs_cmd::fs_read_text,
            fs_cmd::fs_write_text,
            fs_cmd::fs_stat,
            fs_cmd::fs_open_external,
            fs_cmd::fs_reveal,
            fs_cmd::fs_resolve_path,
            fs_cmd::fs_list_dir,
            fs_cmd::fs_cwd,
            fs_cmd::fs_list_drives,
            watcher::watch_file,
            watcher::unwatch_file,
            storage::storage_save_state,
            storage::storage_load_state,
            window_cmd::app_window_minimize,
            window_cmd::app_window_toggle_maximize,
            window_cmd::app_window_is_maximized,
            window_cmd::app_window_close,
            window_cmd::app_window_set_fullscreen,
            window_cmd::app_window_system_menu,
            window_cmd::app_open_emoji_picker,
            window_cmd::app_clipboard_read_text,
            window_cmd::app_clipboard_write_text,
            window_cmd::app_clipboard_has_image,
            window_cmd::app_clipboard_save_image_temp,
            window_cmd::app_clipboard_save_agy_image,
            window_cmd::app_save_dropped_image_temp,
            window_cmd::app_download_and_install_update,
            window_cmd::app_launch_dev_update,
            app_window_set_vibrancy,
            ai_proxy::ai_local_chat_stream,
            ai_proxy::ai_local_chat_cancel,
            wallpaper_engine::watcher::we_set_active,
            wallpaper_engine::watcher::we_get_current
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|app_handle, event| {
            if matches!(event, tauri::RunEvent::Exit | tauri::RunEvent::ExitRequested { .. }) {
                cleanup_app_resources(app_handle);
            }
        });
}

/// Dọn sạch toàn bộ PTY session (cả cây tiến trình con), AI stream, file watcher,
/// Wallpaper Engine watcher và luồng audio/media. Idempotent across window destruction and exit.
fn cleanup_app_resources(app: &tauri::AppHandle) {
    if let Some(ai) = app.try_state::<ai_proxy::AiStreamRegistry>() {
        ai.cancel_all();
    }
    if let Some(mgr) = app.try_state::<PtyManager>() {
        mgr.kill_all_sync();
    }
    if let Some(watcher) = app.try_state::<WatcherManager>() {
        watcher.shutdown();
    }
    if let Some(we) = app.try_state::<wallpaper_engine::WeManager>() {
        we.shutdown();
    }
    audio::shutdown();
}
