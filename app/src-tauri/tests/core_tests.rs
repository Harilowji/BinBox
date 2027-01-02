use app_lib::ai_proxy::{
    parse_local_chat_endpoint, stream_local_http_with, AiStreamEvent, AiStreamRegistry,
};
use app_lib::browser::{check_web_url, is_blocked_overlay_navigation, validate_browser_label};
use app_lib::fs_cmd::{
    fs_list_dir, fs_read_text, fs_resolve_path, fs_stat, fs_write_text,
    validate_external_local_open, validate_external_target, validate_reveal_target,
    validate_write_path,
};
use app_lib::pty::session::{
    clamp_pty_dimensions, sanitize_pty_path_input, utf8_safe_prefix_len, Utf8StreamSplitter,
    MAX_PTY_COLS, MAX_PTY_ROWS,
};
use app_lib::pty::PtyManager;
use app_lib::storage::{load_state_from_path, save_state_to_path, AppSavedState};
use app_lib::wallpaper_engine::parser::{
    extract_pkg_entry, parse_active_wallpaper, parse_pkg_header, resolve_wallpaper_target,
};
use app_lib::watcher::WatcherManager;
use app_lib::window_cmd::{
    append_updater_log, build_apply_update_script, encode_rgba_png, parse_cf_hdrop_wide_paths,
    spawn_apply_update_script, validate_downloaded_installer, validate_dropped_image_path,
    validate_update_download, ApplyUpdateScriptConfig, MAX_UPDATER_LOG_BYTES,
};
use std::fs;
use std::io::{Cursor, Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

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

fn spawn_one_shot_http_server<F>(handler: F) -> (u16, std::thread::JoinHandle<()>)
where
    F: FnOnce(std::net::TcpStream) + Send + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback listener");
    let port = listener.local_addr().unwrap().port();
    let handle = std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
            // Drain the full HTTP request (headers + Content-Length body) so Windows Winsock
            // does not emit TCP RST (os error 10054) on close due to unread recv-buffer bytes.
            let mut req = Vec::new();
            let mut chunk = [0u8; 1024];
            let mut expected_total: Option<usize> = None;
            loop {
                match stream.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        req.extend_from_slice(&chunk[..n]);
                        if expected_total.is_none() {
                            if let Some(pos) = req.windows(4).position(|w| w == b"\r\n\r\n") {
                                let header_end = pos + 4;
                                let header_str = String::from_utf8_lossy(&req[..header_end]);
                                let cl = header_str
                                    .lines()
                                    .find_map(|l| {
                                        let (k, v) = l.split_once(':')?;
                                        if k.trim().eq_ignore_ascii_case("content-length") {
                                            v.trim().parse::<usize>().ok()
                                        } else {
                                            None
                                        }
                                    })
                                    .unwrap_or(0);
                                expected_total = Some(header_end + cl);
                            }
                        }
                        if expected_total.is_some_and(|tot| req.len() >= tot) {
                            break;
                        }
                    }
                }
            }
            handler(stream);
        }
    });
    (port, handle)
}

#[test]
fn ai_proxy_streams_chunked_utf8_content_length_handles_keepalive_errors_and_cancels() {
    // 1. Chunked SSE with multi-byte UTF-8 split right across chunk boundaries
    let sse_full = "data: {\"choices\":[{\"delta\":{\"content\":\"Xin chào ệ 🚀\"}}]}\n\ndata: [DONE]\n\n";
    let sse_bytes = sse_full.as_bytes();
    // Split in the middle of the 3-byte 'ệ' and 4-byte '🚀' characters
    let split_a = sse_full.find('ệ').unwrap() + 1;
    let split_b = sse_full.find('🚀').unwrap() + 2;
    let part1 = sse_bytes[..split_a].to_vec();
    let part2 = sse_bytes[split_a..split_b].to_vec();
    let part3 = sse_bytes[split_b..].to_vec();

    let (port, handle) = spawn_one_shot_http_server(move |mut stream| {
        let header = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n";
        stream.write_all(header.as_bytes()).unwrap();
        for p in [part1, part2, part3] {
            write!(stream, "{:x}\r\n", p.len()).unwrap();
            stream.write_all(&p).unwrap();
            stream.write_all(b"\r\n").unwrap();
            stream.flush().unwrap();
        }
        stream.write_all(b"0\r\n\r\n").unwrap();
        stream.flush().unwrap();
        let _ = stream.shutdown(std::net::Shutdown::Write);
    });

    let ep = parse_local_chat_endpoint(&format!("http://127.0.0.1:{port}/v1")).unwrap();
    let cancelled = AtomicBool::new(false);
    let mut events = Vec::new();
    stream_local_http_with(&ep, None, r#"{"stream":true}"#, Duration::from_secs(5), &cancelled, |ev| {
        events.push(ev);
    })
    .unwrap();
    handle.join().unwrap();

    assert!(matches!(
        &events[0],
        AiStreamEvent::Status { status: 200, content_type } if content_type == "text/event-stream"
    ));
    let combined: String = events
        .iter()
        .filter_map(|e| match e {
            AiStreamEvent::Chunk { data } => Some(data.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(combined, sse_full);

    // 2. Non-chunked Content-Length JSON response
    let json_body = r#"{"choices":[{"message":{"content":"ok"}}]}"#;
    let (port2, handle2) = spawn_one_shot_http_server(move |mut stream| {
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
            json_body.len(),
            json_body
        );
        stream.write_all(resp.as_bytes()).unwrap();
        stream.flush().unwrap();
        let _ = stream.shutdown(std::net::Shutdown::Write);
    });
    let ep2 = parse_local_chat_endpoint(&format!("http://127.0.0.1:{port2}")).unwrap();
    let mut out2 = String::new();
    stream_local_http_with(&ep2, None, "{}", Duration::from_secs(5), &cancelled, |ev| {
        if let AiStreamEvent::Chunk { data } = ev {
            out2.push_str(&data);
        }
    })
    .unwrap();
    handle2.join().unwrap();
    assert_eq!(out2, json_body);

    // 3. HTTP 400 error on keep-alive connection with Content-Length must return promptly (not hang!)
    let (port3, handle3) = spawn_one_shot_http_server(|mut stream| {
        let body = r#"{"error":"bad"}"#;
        let resp = format!(
            "HTTP/1.1 400 Bad Request\r\nConnection: keep-alive\r\nContent-Length: {}\r\n\r\n{}",
            body.len(),
            body
        );
        stream.write_all(resp.as_bytes()).unwrap();
        stream.flush().unwrap();
        // Hold socket open to simulate keep-alive server
        std::thread::sleep(Duration::from_secs(2));
    });
    let ep3 = parse_local_chat_endpoint(&format!("http://127.0.0.1:{port3}/v1")).unwrap();
    let started = Instant::now();
    let err3 = stream_local_http_with(&ep3, None, "{}", Duration::from_secs(15), &cancelled, |_| {})
        .unwrap_err();
    assert!(
        started.elapsed() < Duration::from_millis(1200),
        "HTTP 400 with Content-Length stalled for {:?}",
        started.elapsed()
    );
    assert!(err3.0.contains("HTTP 400") && err3.0.contains("bad"), "unexpected err: {err3:?}");
    assert!(!err3.1);
    let _ = handle3.join();

    // 3b. HTTP 500 on keep-alive WITHOUT Content-Length must also return promptly (bounded by ERROR_BODY_READ_CAP)
    let (port3b, handle3b) = spawn_one_shot_http_server(|mut stream| {
        let resp = "HTTP/1.1 500 Internal Server Error\r\nConnection: keep-alive\r\n\r\nboom";
        let _ = stream.write_all(resp.as_bytes());
        let _ = stream.flush();
        std::thread::sleep(Duration::from_secs(3));
    });
    let ep3b = parse_local_chat_endpoint(&format!("http://127.0.0.1:{port3b}/v1")).unwrap();
    let started3b = Instant::now();
    let err3b = stream_local_http_with(&ep3b, None, "{}", Duration::from_secs(30), &cancelled, |_| {})
        .unwrap_err();
    assert!(
        started3b.elapsed() < Duration::from_secs(3),
        "HTTP 500 without Content-Length stalled for {:?}",
        started3b.elapsed()
    );
    assert!(err3b.0.contains("HTTP 500") && err3b.0.contains("boom"), "unexpected err: {err3b:?}");
    assert!(!err3b.1);
    let _ = handle3b.join();

    // 4. Mid-stream cancellation wakes promptly instead of waiting for full inactivity timeout
    let (port4, handle4) = spawn_one_shot_http_server(|mut stream| {
        let resp = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\ndata: partial\n\n";
        let _ = stream.write_all(resp.as_bytes());
        let _ = stream.flush();
        std::thread::sleep(Duration::from_secs(3));
    });
    let ep4 = parse_local_chat_endpoint(&format!("http://127.0.0.1:{port4}/v1")).unwrap();
    let cancel4 = Arc::new(AtomicBool::new(false));
    let cancel4_trigger = Arc::clone(&cancel4);
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(150));
        cancel4_trigger.store(true, Ordering::Release);
    });
    let t_cancel = Instant::now();
    let err4 = stream_local_http_with(&ep4, None, "{}", Duration::from_secs(30), &cancel4, |_| {})
        .unwrap_err();
    assert!(
        t_cancel.elapsed() < Duration::from_secs(2),
        "cancellation took too long: {:?}",
        t_cancel.elapsed()
    );
    assert_eq!(err4.0, "cancelled");
    assert!(!err4.1);
    let _ = handle4.join();

    // 5. Endpoint validation rejects credentials & control chars; registry cancel_all is safe
    assert!(parse_local_chat_endpoint("http://user:pass@localhost:1234/v1").is_err());
    assert!(parse_local_chat_endpoint("http://localhost:1234/v1\r\nX: 1").is_err());
    let reg = AiStreamRegistry::default();
    reg.cancel("missing");
    reg.cancel_all();

    // 6. Wire-format JSON contract parity with TypeScript LocalStreamEvent
    let status_json = serde_json::to_value(AiStreamEvent::Status {
        status: 200,
        content_type: "text/event-stream".into(),
    })
    .unwrap();
    assert_eq!(status_json["event"], "status");
    assert_eq!(status_json["status"], 200);
    assert_eq!(status_json["content_type"], "text/event-stream");

    let err_json = serde_json::to_value(AiStreamEvent::Error {
        message: "timeout".into(),
        timed_out: true,
    })
    .unwrap();
    assert_eq!(err_json["event"], "error");
    assert_eq!(err_json["timed_out"], true);
    assert_eq!(serde_json::to_value(AiStreamEvent::Done).unwrap()["event"], "done");
    assert_eq!(serde_json::to_value(AiStreamEvent::Cancelled).unwrap()["event"], "cancelled");
}

#[test]
fn browser_label_url_and_overlay_navigation_guards() {
    assert!(validate_browser_label("browser-p1").is_ok());
    assert!(validate_browser_label("browser-panel_12-a").is_ok());
    for bad in [
        "main",
        "",
        "browser-",
        "browser-../main",
        "browser-a b",
        "browser-a/b",
        &format!("browser-{}", "x".repeat(141)),
    ] {
        assert!(validate_browser_label(bad).is_err(), "expected invalid label: {bad:?}");
    }

    assert!(check_web_url("https://example.com/docs?q=1").is_ok());
    assert!(check_web_url("http://localhost:1420/").is_ok());
    for bad_url in [
        "",
        "javascript:alert(1)",
        "file:///C:/Windows/win.ini",
        "data:text/html,<h1>hi</h1>",
        "http://tauri.localhost/",
        "https://asset.localhost/secret",
        "http://ipc.localhost/call",
        "http://",
        "https://example.com/\r\nX: 1",
    ] {
        assert!(check_web_url(bad_url).is_err(), "expected blocked url: {bad_url:?}");
    }

    assert!(is_blocked_overlay_navigation("file:///C:/secret.txt"));
    assert!(is_blocked_overlay_navigation("tauri://localhost/index.html"));
    assert!(is_blocked_overlay_navigation("asset://localhost/image.png"));
    assert!(is_blocked_overlay_navigation("ipc://localhost"));
    assert!(is_blocked_overlay_navigation("http://tauri.localhost/app"));
    assert!(is_blocked_overlay_navigation("https://ASSET.LOCALHOST/x"));
    assert!(!is_blocked_overlay_navigation("https://github.com/Harilowji/BinBox"));
    assert!(!is_blocked_overlay_navigation("about:blank"));
    assert!(!is_blocked_overlay_navigation(""));
}

#[test]
fn fs_cmd_device_names_extended_blocklist_and_bounds() {
    for dev in [
        "CON",
        "NUL",
        "PRN",
        "AUX",
        "CONIN$",
        "CONOUT$",
        "COM1",
        "LPT9",
        r"C:\Temp\nul.txt",
        r"C:\Temp\com1.log",
        r"C:\Temp\con\file.txt",
    ] {
        assert!(validate_reveal_target(dev).is_err(), "reveal must reject {dev:?}");
        assert!(validate_external_target(dev).is_err(), "external must reject {dev:?}");
    }

    for ext in [
        "chm",
        "scf",
        "iso",
        "img",
        "vhd",
        "vhdx",
        "settingcontent-ms",
        "library-ms",
        "jnlp",
        "gadget",
        "msh1",
        "application",
        "theme",
        "themepack",
        "website",
    ] {
        let p = format!(r"C:\Temp\payload.{ext}");
        assert!(validate_external_target(&p).is_err(), "must block .{ext}");
        let trailing = format!(r"C:\Temp\payload.{ext} . ");
        assert!(validate_external_target(&trailing).is_err(), "must block trailing .{ext}");
    }

    let dir = temp_dir("binbox_int_fs_bounds");
    let sub = dir.join("folder");
    fs::create_dir_all(&sub).unwrap();
    assert!(fs_read_text(sub.to_string_lossy().into_owned()).is_err());
    assert!(fs_write_text(sub.to_string_lossy().into_owned(), "x".into(), Some(true)).is_err());

    // Oversized write (> 16 MiB) must be rejected before creating any file
    let huge_target = dir.join("huge.txt");
    let huge_payload = "a".repeat(16 * 1024 * 1024 + 1);
    assert!(fs_write_text(huge_target.to_string_lossy().into_owned(), huge_payload, None).is_err());
    assert!(!huge_target.exists());

    // validate_external_local_open validates real local files and blocks executables
    let ok_txt = dir.join("readme.txt");
    let bad_exe = dir.join("tool.exe");
    fs::write(&ok_txt, "hello").unwrap();
    fs::write(&bad_exe, b"MZ").unwrap();
    assert!(validate_external_local_open(&ok_txt.to_string_lossy()).is_ok());
    assert!(validate_external_local_open(&bad_exe.to_string_lossy()).is_err());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn watcher_and_storage_validation_and_size_caps() {
    let watcher = WatcherManager::default();
    assert!(watcher.unwatch(r"\\attacker\share\file.txt").is_err());
    assert!(watcher.unwatch(r"C:\Temp\file.txt:ads").is_err());
    assert!(watcher.unwatch("CON").is_err());

    let dir = temp_dir("binbox_int_storage_caps");
    let state_path = dir.join("state.json");
    assert!(load_state_from_path(&state_path).unwrap().is_none());

    // Malformed JSON must propagate an error instead of panicking
    fs::write(&state_path, b"{not valid json").unwrap();
    assert!(load_state_from_path(&state_path).is_err());

    // Oversized state (> 8 MiB) must be rejected on save and load
    let giant = AppSavedState {
        layout: None,
        panels: Some(serde_json::json!(vec!["x".repeat(1024 * 1024); 9])),
        focused: None,
        theme_opts: None,
        workspaces: None,
        active_workspace_id: None,
        background_settings: None,
    };
    assert!(save_state_to_path(&state_path, &giant).is_err());

    fs::write(&state_path, vec![b' '; 8 * 1024 * 1024 + 16]).unwrap();
    assert!(load_state_from_path(&state_path).is_err());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn pty_dimension_clamping_path_sanitization_and_missing_session_write() {
    assert_eq!(clamp_pty_dimensions(0, 0), (1, 1));
    assert_eq!(clamp_pty_dimensions(24, 80), (24, 80));
    assert_eq!(clamp_pty_dimensions(u16::MAX, 9999), (MAX_PTY_ROWS, MAX_PTY_COLS));

    assert_eq!(sanitize_pty_path_input(Some(r" D:\Project ")).as_deref(), Some(r"D:\Project"));
    for bad in [
        None,
        Some("   "),
        Some(r"\\attacker\share"),
        Some(r"\/attacker\share"),
        Some(r"C:\Temp\dir:ads"),
        Some("C:\\Temp\\bad\0dir"),
        Some(r"C:\Temp\CON"),
        Some("COM1"),
    ] {
        assert!(sanitize_pty_path_input(bad).is_none(), "expected None for {bad:?}");
    }

    let mgr = PtyManager::default();
    assert!(mgr.write(42, b"echo hi\r\n").is_err());
}

#[test]
fn window_cmd_hdrop_parsing_png_roundtrip_and_drop_guards() {
    // 1. CF_HDROP parsing with aligned (20) AND odd/unaligned (21) pFiles offsets
    let make_dropfiles = |p_files: usize, f_wide: i32, paths: &[&str]| -> Vec<u8> {
        let mut buf = vec![0u8; p_files.max(20)];
        buf[0..4].copy_from_slice(&(p_files as u32).to_le_bytes());
        buf[16..20].copy_from_slice(&f_wide.to_le_bytes());
        for p in paths {
            for u in p.encode_utf16() {
                buf.extend_from_slice(&u.to_le_bytes());
            }
            buf.extend_from_slice(&0u16.to_le_bytes());
        }
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf
    };

    let expected = vec![r"D:\Ảnh\clip 1.png".to_string(), r"C:\Temp\b.webp".to_string()];
    let aligned = make_dropfiles(20, 1, &[&expected[0], &expected[1]]);
    let unaligned = make_dropfiles(21, 1, &[&expected[0], &expected[1]]);
    assert_eq!(parse_cf_hdrop_wide_paths(&aligned), expected);
    assert_eq!(parse_cf_hdrop_wide_paths(&unaligned), expected);
    assert!(parse_cf_hdrop_wide_paths(&make_dropfiles(20, 0, &["C:\\a.png"])).is_empty());
    assert!(parse_cf_hdrop_wide_paths(&[0u8; 10]).is_empty());

    // 2. PNG encoding round-trip + dimension validation
    let (w, h) = (4u32, 3u32);
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for i in 0..(w * h) {
        rgba.extend_from_slice(&[(i * 17) as u8, (i * 31) as u8, (i * 53) as u8, 255]);
    }
    let png_bytes = encode_rgba_png(w, h, &rgba).unwrap();
    let decoded = image::load_from_memory(&png_bytes).unwrap().to_rgba8();
    assert_eq!(decoded.dimensions(), (w, h));
    assert_eq!(decoded.as_raw(), &rgba);
    assert!(encode_rgba_png(w, h, &rgba[..4]).is_err());
    assert!(encode_rgba_png(u32::MAX, u32::MAX, &[]).is_err());

    // 3. validate_dropped_image_path rejects UNC aliases, ADS, device names, and non-images
    for bad in [
        r"\/host\share\a.png",
        r"\??\C:\a.png",
        r"C:\Temp\a.png:ads",
        r"C:\Temp\CON.png",
        r"C:\Temp\vector.svg",
    ] {
        assert!(validate_dropped_image_path(std::path::Path::new(bad)).is_err(), "{bad:?}");
    }
}

#[test]
fn wallpaper_engine_parser_rejects_unc_and_validates_pkgv() {
    let dir = temp_dir("binbox_int_we_pkg");
    let cache_dir = dir.join("cache");
    fs::create_dir_all(&cache_dir).unwrap();

    // Config pointing at UNC share must be rejected
    let cfg_path = dir.join("config.json");
    let cfg = serde_json::json!({
        "User": {
            "general": {
                "wallpaperconfig": {
                    "selectedwallpapers": {
                        "Monitor1": { "file": r"\\attacker\share\project.json" }
                    }
                }
            }
        }
    });
    fs::write(&cfg_path, serde_json::to_string(&cfg).unwrap()).unwrap();
    assert!(parse_active_wallpaper(&cfg_path, &cache_dir).is_err());

    // Invalid PKGV magic and excessive file_count must be rejected
    let mut bad_magic = Vec::new();
    bad_magic.extend_from_slice(&8u32.to_le_bytes());
    bad_magic.extend_from_slice(b"BADM0001");
    bad_magic.extend_from_slice(&0u32.to_le_bytes());
    assert!(parse_pkg_header(&mut Cursor::new(bad_magic)).is_err());

    let mut huge_count = Vec::new();
    huge_count.extend_from_slice(&8u32.to_le_bytes());
    huge_count.extend_from_slice(b"PKGV0001");
    huge_count.extend_from_slice(&100_000u32.to_le_bytes());
    assert!(parse_pkg_header(&mut Cursor::new(huge_count)).is_err());

    // Valid synthetic PKGV archive round-trip extraction
    let payload = b"fake-mp4-stream-bytes";
    let mut pkg = Vec::new();
    pkg.extend_from_slice(&8u32.to_le_bytes());
    pkg.extend_from_slice(b"PKGV0001");
    pkg.extend_from_slice(&1u32.to_le_bytes()); // 1 entry
    let name = b"bg.mp4";
    pkg.extend_from_slice(&(name.len() as u32).to_le_bytes());
    pkg.extend_from_slice(name);
    pkg.extend_from_slice(&0u32.to_le_bytes()); // offset 0
    pkg.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    pkg.extend_from_slice(payload);

    let mut cursor = Cursor::new(pkg);
    let (ver, entries, data_start) = parse_pkg_header(&mut cursor).unwrap();
    assert_eq!(ver, "PKGV0001");
    assert_eq!(entries.len(), 1);
    let extracted = cache_dir.join("extracted.mp4");
    extract_pkg_entry(&mut cursor, data_start, &entries[0], &extracted).unwrap();
    assert_eq!(fs::read(&extracted).unwrap(), payload);

    let _ = fs::remove_dir_all(&dir);
}

fn target_test_dir(prefix: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join(format!("{prefix}_{nanos}"));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn updater_log_is_persistent_and_bounded() {
    let dir = target_test_dir("updater_log_test");
    let log_path = dir.join("logs").join("updater.log");

    append_updater_log(&log_path, "start pid=123 url=https://github.com/Harilowji/BinBox");
    let first = fs::read_to_string(&log_path).unwrap();
    assert!(first.contains("[rust] start pid=123"));
    assert!(first.contains('T') && first.contains("Z]"), "log must include UTC timestamp: {first}");

    // Seed an oversized log file and verify append_updater_log rotates/truncates it within cap
    let filler = "x".repeat(MAX_UPDATER_LOG_BYTES as usize + 4096);
    fs::write(&log_path, filler).unwrap();
    append_updater_log(&log_path, "after_rotation_entry");

    let meta = fs::metadata(&log_path).unwrap();
    assert!(
        meta.len() <= MAX_UPDATER_LOG_BYTES,
        "updater.log must stay bounded <= {MAX_UPDATER_LOG_BYTES}, got {}",
        meta.len()
    );
    let after = fs::read_to_string(&log_path).unwrap();
    assert!(after.contains("after_rotation_entry"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn updater_installer_magic_byte_validation() {
    let dir = target_test_dir("updater_magic_test");

    // Valid minimal PE header: "MZ" + e_lfanew=0x80 + "PE\0\0" at 0x80
    let mut valid_pe = vec![0u8; 256];
    valid_pe[0..2].copy_from_slice(b"MZ");
    valid_pe[60..64].copy_from_slice(&0x80u32.to_le_bytes());
    valid_pe[0x80..0x84].copy_from_slice(b"PE\0\0");
    let pe_path = dir.join("BinBox.Studio_0.2.8_x64-setup.exe");
    fs::write(&pe_path, &valid_pe).unwrap();
    assert_eq!(
        validate_downloaded_installer(&pe_path, "BinBox.Studio_0.2.8_x64-setup.exe", 128).unwrap(),
        256
    );
    // Fails if below minimum byte size
    assert!(validate_downloaded_installer(&pe_path, "BinBox.Studio_0.2.8_x64-setup.exe", 512).is_err());

    // HTML error page disguised as .exe must be rejected
    let html_exe = dir.join("html-setup.exe");
    fs::write(&html_exe, "<!DOCTYPE html><html>404 Not Found</html>".repeat(20)).unwrap();
    assert!(validate_downloaded_installer(&html_exe, "html-setup.exe", 64).is_err());

    // "MZ" without valid PE\0\0 signature must be rejected
    let mut bad_pe = vec![0u8; 256];
    bad_pe[0..2].copy_from_slice(b"MZ");
    bad_pe[60..64].copy_from_slice(&0x80u32.to_le_bytes());
    bad_pe[0x80..0x84].copy_from_slice(b"NOPE");
    let bad_pe_path = dir.join("corrupt-setup.exe");
    fs::write(&bad_pe_path, &bad_pe).unwrap();
    assert!(validate_downloaded_installer(&bad_pe_path, "corrupt-setup.exe", 64).is_err());

    // Valid OLE2 MSI magic bytes
    let mut valid_msi = vec![0u8; 256];
    valid_msi[0..8].copy_from_slice(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]);
    let msi_path = dir.join("BinBox.Studio_0.2.8_x64_en-US.msi");
    fs::write(&msi_path, &valid_msi).unwrap();
    assert_eq!(
        validate_downloaded_installer(&msi_path, "BinBox.Studio_0.2.8_x64_en-US.msi", 128).unwrap(),
        256
    );

    // Non-OLE2 bytes disguised as .msi must be rejected
    let bad_msi_path = dir.join("corrupt.msi");
    fs::write(&bad_msi_path, &valid_pe).unwrap();
    assert!(validate_downloaded_installer(&bad_msi_path, "corrupt.msi", 64).is_err());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn updater_script_generation_enforces_install_dir_pid_wait_quoting_and_logging() {
    let cfg = ApplyUpdateScriptConfig {
        old_pid: 4242,
        current_exe: PathBuf::from(r"C:\Users\John Doe\AppData\Local\BinBox Studio (x86)\BinBox Studio.exe"),
        installer_path: PathBuf::from(r"C:\Users\John Doe\AppData\Local\Temp\binbox-update-4242\BinBox.Studio_0.2.8_x64-setup.exe"),
        asset_name: "BinBox.Studio_0.2.8_x64-setup.exe".to_string(),
        log_path: PathBuf::from(r"C:\Users\John Doe\AppData\Local\com.binbox.workspace\logs\updater.log"),
        target_url: "https://github.com/Harilowji/BinBox/releases/download/v0.2.8/BinBox.Studio_0.2.8_x64-setup.exe".to_string(),
        downloaded_bytes: 3_988_140,
        relaunch: true,
    };
    let script = build_apply_update_script(&cfg).unwrap();

    assert!(script.contains("setlocal DisableDelayedExpansion"));
    assert!(
        !script.lines().any(|line| {
            let trimmed = line.trim_start().to_ascii_lowercase();
            trimmed.starts_with("timeout ") || trimmed.contains("timeout.exe")
        }),
        "generated script must never invoke timeout.exe (fails under CREATE_NO_WINDOW)"
    );
    assert!(script.contains("tasklist.exe"));
    assert!(script.contains("PING.EXE"));
    assert!(
        script.contains(r#"start /wait "" "%INST%" /S /D=%INSTALL_DIR%"#),
        "NSIS invocation must pass unquoted /D=%INSTALL_DIR% as final arg:\n{script}"
    );
    assert!(script.contains(r#"start "" /D "%INSTALL_DIR%" "%RELAUNCH_EXE%""#));
    assert!(script.contains(r#">>"%LOG_FILE%" echo"#));
    assert!(script.contains("app.exe"));
    assert!(script.contains("BinBox Studio.exe"));

    // MSI script must pass INSTALLDIR="%INSTALL_DIR%" and accept exit codes 0 and 3010
    let mut msi_cfg = cfg.clone();
    msi_cfg.asset_name = "BinBox.Studio_0.2.8_x64_en-US.msi".to_string();
    msi_cfg.installer_path = PathBuf::from(r"C:\Temp\BinBox.Studio_0.2.8_x64_en-US.msi");
    let msi_script = build_apply_update_script(&msi_cfg).unwrap();
    assert!(msi_script.contains(r#"INSTALLDIR="%INSTALL_DIR%""#));
    assert!(msi_script.contains("3010"));

    // Reject drive root install dir and shell metacharacters
    let mut root_cfg = cfg.clone();
    root_cfg.current_exe = PathBuf::from(r"C:\BinBox Studio.exe");
    assert!(build_apply_update_script(&root_cfg).is_err());

    let mut bad_cfg = cfg;
    bad_cfg.current_exe = PathBuf::from(r"C:\Users\Bad&User\BinBox Studio\BinBox Studio.exe");
    assert!(build_apply_update_script(&bad_cfg).is_err());
}

#[cfg(windows)]
#[test]
fn updater_script_dry_run_waits_for_pid_replaces_binary_syncs_alias_and_handles_errors() {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let root = target_test_dir("updater_dry_run (x86)");
    let log_path = root.join("logs with space").join("updater.log");
    fs::create_dir_all(log_path.parent().unwrap()).unwrap();

    // --- Scenario 1: Live PID wait + spaces & parens quoting + in-place replacement + real relaunch ---
    let install_dir1 = root.join("BinBox Studio (Run 1)");
    let stage_dir1 = root.join("stage dir (1)");
    fs::create_dir_all(&install_dir1).unwrap();
    fs::create_dir_all(&stage_dir1).unwrap();

    let current_exe1 = install_dir1.join("BinBox Studio.cmd");
    let relaunch_marker = install_dir1.join("relaunch_v2.marker");
    let installer_args_log = stage_dir1.join("received_args.txt");
    fs::write(&current_exe1, "@echo off\r\necho OLD_V1\r\nexit 0\r\n").unwrap();

    // Spawn a real dummy background process that exits after ~2s
    let mut dummy_old_proc = Command::new("cmd.exe")
        .args(["/D", "/C", "ping -n 3 127.0.0.1 >nul"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .expect("spawn dummy old process");
    let dummy_pid = dummy_old_proc.id();

    let fake_installer1 = stage_dir1.join("BinBox.Studio_0.2.8_x64-setup.cmd");
    let fake_installer1_body = format!(
        "@echo off\r\n\
         setlocal DisableDelayedExpansion\r\n\
         >>\"{args_log}\" echo %*\r\n\
         \"%SystemRoot%\\System32\\tasklist.exe\" /FI \"PID eq {pid}\" /NH /FO CSV 2>nul | \"%SystemRoot%\\System32\\findstr.exe\" /C:\",\\\"{pid}\\\",\" >nul 2>&1\r\n\
         if not errorlevel 1 exit 99\r\n\
         >\"{target}\" echo @echo off\r\n\
         >>\"{target}\" echo ^>\"{marker}\" echo RELAUNCHED_V2\r\n\
         >>\"{target}\" echo exit 0\r\n\
         exit 0\r\n",
        args_log = installer_args_log.to_string_lossy(),
        pid = dummy_pid,
        target = current_exe1.to_string_lossy(),
        marker = relaunch_marker.to_string_lossy(),
    );
    fs::write(&fake_installer1, fake_installer1_body).unwrap();

    let cfg1 = ApplyUpdateScriptConfig {
        old_pid: dummy_pid,
        current_exe: current_exe1.clone(),
        installer_path: fake_installer1.clone(),
        asset_name: "BinBox.Studio_0.2.8_x64-setup.exe".to_string(),
        log_path: log_path.clone(),
        target_url: "https://github.com/Harilowji/BinBox/releases/download/v0.2.8/BinBox.Studio_0.2.8_x64-setup.exe".to_string(),
        downloaded_bytes: 3_988_140,
        relaunch: true,
    };
    let script1_path = stage_dir1.join("apply_update.cmd");
    fs::write(&script1_path, build_apply_update_script(&cfg1).unwrap()).unwrap();

    let mut child1 = spawn_apply_update_script(&script1_path).unwrap();
    let status1 = child1.wait().expect("wait for apply_update.cmd scenario 1");
    let _ = dummy_old_proc.wait();

    assert!(
        status1.success(),
        "Scenario 1 apply_update.cmd failed with {:?}. Log:\n{}",
        status1.code(),
        fs::read_to_string(&log_path).unwrap_or_default()
    );

    let received_args = fs::read_to_string(&installer_args_log).unwrap();
    let expected_arg_suffix = format!("/S /D={}", install_dir1.to_string_lossy());
    assert!(
        received_args.trim().contains(&expected_arg_suffix),
        "Expected installer to receive `{expected_arg_suffix}`, got `{received_args}`"
    );
    assert!(!fake_installer1.exists(), "Temp installer file should be deleted after apply");

    // Wait briefly for detached relaunched V2 marker script to flush its marker file
    let deadline = Instant::now() + Duration::from_secs(5);
    while !relaunch_marker.exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(
        relaunch_marker.exists(),
        "Relaunched V2 script never ran! Log:\n{}",
        fs::read_to_string(&log_path).unwrap_or_default()
    );
    assert!(fs::read_to_string(&relaunch_marker).unwrap().contains("RELAUNCHED_V2"));

    // --- Scenario 2: Alias sync (running `BinBox Studio.exe` while NSIS installer only writes `app.exe`) ---
    let install_dir2 = root.join("BinBox Studio (Alias Sync)");
    let stage_dir2 = root.join("stage dir (2)");
    fs::create_dir_all(&install_dir2).unwrap();
    fs::create_dir_all(&stage_dir2).unwrap();

    let brand_exe = install_dir2.join("BinBox Studio.exe");
    let app_exe = install_dir2.join("app.exe");
    fs::write(&brand_exe, b"OLD_V026_BINARY").unwrap();
    fs::write(&app_exe, b"OLD_V026_BINARY").unwrap();

    let fake_installer2 = stage_dir2.join("BinBox.Studio_0.2.8_x64-setup.cmd");
    let fake_installer2_body = format!(
        "@echo off\r\n\
         >\"{app_exe}\" echo NEW_V028_BINARY\r\n\
         exit 0\r\n",
        app_exe = app_exe.to_string_lossy(),
    );
    fs::write(&fake_installer2, fake_installer2_body).unwrap();

    let cfg2 = ApplyUpdateScriptConfig {
        old_pid: 9_999_999,
        current_exe: brand_exe.clone(),
        installer_path: fake_installer2.clone(),
        asset_name: "BinBox.Studio_0.2.8_x64-setup.exe".to_string(),
        log_path: log_path.clone(),
        target_url: "https://github.com/Harilowji/BinBox/releases/download/v0.2.8/BinBox.Studio_0.2.8_x64-setup.exe".to_string(),
        downloaded_bytes: 4_000_000,
        relaunch: false,
    };
    let script2_path = stage_dir2.join("apply_update.cmd");
    fs::write(&script2_path, build_apply_update_script(&cfg2).unwrap()).unwrap();

    let status2 = spawn_apply_update_script(&script2_path).unwrap().wait().unwrap();
    assert!(
        status2.success(),
        "Scenario 2 failed with {:?}. Log:\n{}",
        status2.code(),
        fs::read_to_string(&log_path).unwrap_or_default()
    );
    assert!(fs::read_to_string(&app_exe).unwrap().contains("NEW_V028_BINARY"));
    assert!(
        fs::read_to_string(&brand_exe).unwrap().contains("NEW_V028_BINARY"),
        "BinBox Studio.exe must be synced from newly installed app.exe!"
    );
    assert!(!install_dir2.join("app.exe.pre_update").exists());

    // --- Scenario 3: Installer failure restores `.pre_update` and propagates non-zero exit code ---
    let install_dir3 = root.join("BinBox Studio (Fail Rollback)");
    let stage_dir3 = root.join("stage dir (3)");
    fs::create_dir_all(&install_dir3).unwrap();
    fs::create_dir_all(&stage_dir3).unwrap();

    let brand_exe3 = install_dir3.join("BinBox Studio.exe");
    let app_exe3 = install_dir3.join("app.exe");
    fs::write(&brand_exe3, b"STABLE_V026").unwrap();
    fs::write(&app_exe3, b"STABLE_V026").unwrap();

    let fake_installer3 = stage_dir3.join("BinBox.Studio_0.2.8_x64-setup.cmd");
    fs::write(&fake_installer3, "@echo off\r\nexit 7\r\n").unwrap();

    let cfg3 = ApplyUpdateScriptConfig {
        old_pid: 9_999_999,
        current_exe: brand_exe3.clone(),
        installer_path: fake_installer3.clone(),
        asset_name: "BinBox.Studio_0.2.8_x64-setup.exe".to_string(),
        log_path: log_path.clone(),
        target_url: "https://github.com/Harilowji/BinBox/releases/download/v0.2.8/BinBox.Studio_0.2.8_x64-setup.exe".to_string(),
        downloaded_bytes: 4_000_000,
        relaunch: false,
    };
    let script3_path = stage_dir3.join("apply_update.cmd");
    fs::write(&script3_path, build_apply_update_script(&cfg3).unwrap()).unwrap();

    let status3 = spawn_apply_update_script(&script3_path).unwrap().wait().unwrap();
    assert_eq!(status3.code(), Some(7), "Installer exit code 7 must propagate");
    assert_eq!(fs::read(&brand_exe3).unwrap(), b"STABLE_V026");
    assert_eq!(fs::read(&app_exe3).unwrap(), b"STABLE_V026", "app.exe must be restored on rollback");

    let full_log = fs::read_to_string(&log_path).unwrap();
    assert!(full_log.contains("pid_exited"), "log missing pid_exited:\n{full_log}");
    assert!(full_log.contains("installer_exit_code=0"), "log missing exit 0:\n{full_log}");
    assert!(full_log.contains("sync_primary_ok"), "log missing sync_primary_ok:\n{full_log}");
    assert!(full_log.contains("relaunch_target="), "log missing relaunch_target:\n{full_log}");
    assert!(full_log.contains("installer_exit_code=7"), "log missing exit 7:\n{full_log}");
    assert!(full_log.contains("status=install_failed"), "log missing install_failed:\n{full_log}");

    let _ = fs::remove_dir_all(&root);
}
