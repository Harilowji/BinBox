use app_lib::ai_proxy::parse_local_chat_endpoint;
use app_lib::fs_cmd::{
    fs_list_dir, fs_read_text, fs_resolve_path, fs_stat, fs_write_text, validate_external_target,
    validate_reveal_target, validate_write_path,
};
use app_lib::pty::session::{utf8_safe_prefix_len, Utf8StreamSplitter};
use app_lib::pty::PtyManager;
use app_lib::storage::{load_state_from_path, save_state_to_path, AppSavedState};
use app_lib::wallpaper_engine::parser::{parse_active_wallpaper, resolve_wallpaper_target};
use app_lib::watcher::WatcherManager;
use app_lib::window_cmd::{validate_dropped_image_path, validate_update_download};
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

fn temp_dir(prefix: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("{prefix}_{nanos}"));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn fs_roundtrip_resolve_and_listing() {
    let dir = temp_dir("binbox_int_fs");
    let nested = dir.join("sub").join("note.txt");
    fs_write_text(nested.to_string_lossy().to_string(), "binbox ok".to_string(), None).unwrap();

    let content = fs_read_text(nested.to_string_lossy().to_string()).unwrap();
    assert_eq!(content, "binbox ok");

    let stat = fs_stat(nested.to_string_lossy().to_string()).unwrap();
    assert!(stat.is_file);
    assert_eq!(stat.size_bytes, 9);

    let resolved = fs_resolve_path(
        Some(dir.to_string_lossy().to_string()),
        "'sub/note.txt'".to_string(),
    )
    .unwrap();
    assert!(resolved.ends_with("note.txt"));

    fs::create_dir_all(dir.join("zebra_dir")).unwrap();
    fs::write(dir.join(".hidden"), b"secret").unwrap();
    let listing = fs_list_dir(Some(dir.to_string_lossy().to_string()), None).unwrap();
    let names: Vec<&str> = listing.entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, vec!["sub", "zebra_dir"]);

    let listing_with_hidden =
        fs_list_dir(Some(dir.to_string_lossy().to_string()), Some(true)).unwrap();
    let names_with_hidden: Vec<&str> = listing_with_hidden
        .entries
        .iter()
        .map(|e| e.name.as_str())
        .collect();
    assert_eq!(names_with_hidden, vec!["sub", "zebra_dir", ".hidden"]);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn fs_create_never_clobbers_and_preserves_utf8_bytes() {
    let dir = temp_dir("binbox_guard");
    let file = dir.join("notes [1] # (draft) & 100%.diff");
    let path = file.to_string_lossy().into_owned();
    let text = "Xin ch\u{e0}o\r\n";
    fs_write_text(path.clone(), text.into(), None).unwrap();
    for flag in [None, Some(false)] {
        assert_eq!(fs_write_text(path.clone(), "clobber".into(), flag).unwrap_err(), "FILE_EXISTS");
        assert_eq!(fs::read(&file).unwrap(), text.as_bytes());
    }
    fs_write_text(path.clone(), "\u{feff}new\n".into(), Some(true)).unwrap();
    assert_eq!(fs_read_text(path.clone()).unwrap(), "\u{feff}new\n");
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
    for bytes in [b"abc\0def".as_slice(), &[0xff, 0xfe]] {
        fs::write(&file, bytes).unwrap();
        assert!(fs_read_text(path.clone()).is_err());
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn fs_rejects_windows_path_aliases_before_io() {
    for path in [
        r"\/host\share\note", r"/\host\share\note", r"\??\C:\note", r"\\.\pipe\thing",
        r"C:relative", r"C:", r"C:\foo\..\bar", r"..\note", r"C:\stream:$DATA",
        r"C:\nul.txt", r"C:\com1.log", r"C:\aux \file", r"C:\note.", "C:\\note\n",
    ] {
        assert!(validate_write_path(path).is_err(), "{path:?}");
    }
    for path in [r"\/host\share\note", r"/\host\share\note", r"C:\note:stream"] {
        assert!(validate_reveal_target(path).is_err());
        assert!(validate_external_target(path).is_err());
    }
}

#[cfg(windows)]
#[test]
fn fs_long_path_atomic_write() {
    let dir = temp_dir("binbox_long");
    let file = dir.join("x".repeat(135)).join("y".repeat(135)).join("note.txt");
    let path = file.to_string_lossy().into_owned();
    fs_write_text(path.clone(), "old".into(), None).unwrap();
    fs_write_text(path.clone(), "new".into(), Some(true)).unwrap();
    assert_eq!(fs_read_text(path).unwrap(), "new");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn wallpaper_engine_parse_active_scene_wallpaper() {
    let dir = temp_dir("binbox_int_we");
    let wp_dir = dir.join("wp1");
    let cache_dir = dir.join("cache");
    fs::create_dir_all(&wp_dir).unwrap();
    fs::create_dir_all(&cache_dir).unwrap();

    fs::write(wp_dir.join("preview.jpg"), b"jpg").unwrap();
    let proj_path = wp_dir.join("project.json");
    fs::write(&proj_path, r#"{"title":"Neon Grid","file":"scene.pkg"}"#).unwrap();

    let cfg_path = dir.join("config.json");
    let cfg = serde_json::json!({
        "?config": { "general": {} },
        "Shadow": {
            "general": {
                "wallpaperconfig": {
                    "selectedwallpapers": {
                        "Monitor1": {
                            "file": proj_path.to_string_lossy().replace('\\', "/")
                        }
                    }
                }
            }
        }
    });
    fs::write(&cfg_path, serde_json::to_string(&cfg).unwrap()).unwrap();

    let info = parse_active_wallpaper(&cfg_path, &cache_dir).unwrap();
    assert_eq!(info.title.as_deref(), Some("Neon Grid"));
    assert_eq!(info.wallpaper_type, "scene");
    assert!(!info.is_video);
    assert!(info
        .thumbnail_path
        .as_deref()
        .unwrap_or("")
        .ends_with("preview.jpg"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn utf8_splitter_preserves_vietnamese_emoji_and_ansi_across_chunk_boundaries() {
    let text = "\x1b[32mXin chào Tiếng Việt ệ ă đ 🚀🔥\x1b[0m\r\n";
    let raw = text.as_bytes();

    // Feed 1 byte at a time (worst-case chunk split across every multibyte boundary)
    let mut splitter = Utf8StreamSplitter::with_capacity(64);
    let mut reconstructed = Vec::new();
    for byte in raw {
        splitter.push(std::slice::from_ref(byte));
        if let Some(chunk) = splitter.take_safe() {
            // Every emitted chunk must be valid UTF-8 on its own!
            assert!(
                std::str::from_utf8(&chunk).is_ok(),
                "emitted chunk split a UTF-8 sequence: {chunk:?}"
            );
            reconstructed.extend_from_slice(&chunk);
        }
    }
    if let Some(rem) = splitter.flush_all() {
        reconstructed.extend_from_slice(&rem);
    }
    assert_eq!(String::from_utf8(reconstructed).unwrap(), text);
}

#[test]
fn utf8_safe_prefix_never_stalls_on_invalid_or_overlong_bytes() {
    // Illegal overlong lead 0xC0, surrogate prefix [0xED, 0xA0], stray continuations
    assert_eq!(utf8_safe_prefix_len(&[0xC0]), 1);
    assert_eq!(utf8_safe_prefix_len(&[0xED, 0xA0]), 2);
    assert_eq!(utf8_safe_prefix_len(&[0x80, 0x80, 0x80]), 3);
    assert_eq!(utf8_safe_prefix_len(&[b'A', 0xF0, 0x9F]), 1);
    assert_eq!(utf8_safe_prefix_len(&[b'A', 0xF0, 0x9F, 0x9A, 0x80]), 5);
}

#[test]
fn pty_manager_and_watcher_shutdown_are_idempotent() {
    let mgr = PtyManager::default();
    assert!(!mgr.is_alive(999));
    mgr.kill(999);
    mgr.kill_all();
    mgr.kill_all_sync();

    let watcher = WatcherManager::default();
    watcher.shutdown();
    watcher.shutdown();
}

#[cfg(windows)]
#[test]
fn process_job_terminates_assigned_child_on_drop() {
    use app_lib::pty::session::ProcessJob;
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let job = ProcessJob::new_kill_on_close().expect("Job Object creation should succeed");
    let mut child = Command::new("cmd.exe")
        .args(["/C", "ping -n 30 127.0.0.1 >nul"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .expect("spawn cmd.exe failed");

    assert!(job.assign_pid(child.id()), "assigning child PID to Job Object must succeed");
    drop(job);

    // Child should be terminated almost immediately by the Job Object
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    let mut exited = false;
    while std::time::Instant::now() < deadline {
        if let Ok(Some(_)) = child.try_wait() {
            exited = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    if !exited {
        let _ = child.kill();
        let _ = child.wait();
    }
    assert!(exited, "child process assigned to ProcessJob was not terminated on drop");
}

#[test]
fn security_hardening_guards_updater_dropped_files_fs_and_we_parser() {
    // 1. Updater URL & asset validation
    assert!(validate_update_download(
        "https://github.com/Harilowji/BinBox/releases/download/v0.2.7/BinBox.Studio_0.2.7_x64-setup.exe",
        "BinBox.Studio_0.2.7_x64-setup.exe",
    )
    .is_ok());
    assert!(validate_update_download(
        "https://github.com/other/repo/releases/download/v1.0/setup.exe",
        "setup.exe",
    )
    .is_err());
    assert!(validate_update_download(
        "https://github.com/Harilowji/BinBox/releases/download/v0.2.7/setup.exe",
        "..\\escape.exe",
    )
    .is_err());

    // 2. External opener & File Explorer reveal validation
    assert!(validate_external_target(r"C:\Temp\evil.exe::$DATA").is_err());
    assert!(validate_external_target("C:\\Temp\\evil.wsf . ").is_err());
    assert!(validate_reveal_target(r"\\attacker\share\file.txt").is_err());

    // 3. Dropped image allowlist + atomic storage + WE traversal/recursion guard
    let dir = temp_dir("binbox_int_hardening");
    let bad_drop = dir.join("script.bat");
    let good_drop = dir.join("clip.webp");
    fs::write(&bad_drop, b"@echo off").unwrap();
    fs::write(&good_drop, b"RIFF").unwrap();
    assert!(validate_dropped_image_path(&bad_drop).is_err());
    assert_eq!(validate_dropped_image_path(&good_drop).unwrap(), "webp");

    let state_path = dir.join("state.json");
    let sample_state = AppSavedState {
        layout: Some(serde_json::json!({ "kind": "leaf", "key": "p1" })),
        panels: Some(serde_json::json!([])),
        focused: Some("p1".to_string()),
        theme_opts: None,
        workspaces: None,
        active_workspace_id: Some("ws_1".to_string()),
        background_settings: None,
    };
    save_state_to_path(&state_path, &sample_state).unwrap();
    let loaded = load_state_from_path(&state_path).unwrap().unwrap();
    assert_eq!(loaded.focused.as_deref(), Some("p1"));

    let wp_dir = dir.join("wp");
    let cache = dir.join("we_cache");
    fs::create_dir_all(&wp_dir).unwrap();
    fs::create_dir_all(&cache).unwrap();
    let proj = wp_dir.join("project.json");
    fs::write(&proj, r#"{"title":"Safe","file":"project.json","preview":"../clip.webp"}"#).unwrap();
    let info = resolve_wallpaper_target(&proj, &cache).unwrap();
    assert_eq!(info.title.as_deref(), Some("Safe"));
    assert!(info.thumbnail_path.is_none());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn local_ai_proxy_endpoint_normalization_and_write_path_guards() {
    // 1. Local AI proxy accepts localhost / 127.0.0.1 / ::1 and normalizes /v1/chat/completions
    let ep1 = parse_local_chat_endpoint("http://localhost:1234/v1").unwrap();
    assert_eq!(ep1.port, 1234);
    assert_eq!(ep1.path, "/v1/chat/completions");

    let ep2 = parse_local_chat_endpoint("http://127.0.0.1:1234").unwrap();
    assert_eq!(ep2.path, "/v1/chat/completions");

    let ep3 = parse_local_chat_endpoint("http://localhost:1234/v1/chat/completions").unwrap();
    assert_eq!(ep3.path, "/v1/chat/completions");

    // Non-loopback or non-http endpoints must be rejected by the local proxy
    assert!(parse_local_chat_endpoint("https://api.openai.com/v1").is_err());
    assert!(parse_local_chat_endpoint("http://192.168.1.10:1234/v1").is_err());
    assert!(parse_local_chat_endpoint("file:///etc/passwd").is_err());

    // 2. fs_write_text rejects UNC, ADS, and control characters
    assert!(validate_write_path(r"\\attacker\share\pwn.txt").is_err());
    assert!(validate_write_path(r"C:\Temp\note.txt:evil").is_err());
    assert!(validate_write_path("C:\\Temp\\bad\0.txt").is_err());
    assert!(validate_write_path(r"C:\Temp\ok.txt").is_ok());
}
