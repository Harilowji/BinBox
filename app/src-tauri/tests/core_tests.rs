use app_lib::fs_cmd::{fs_list_dir, fs_read_text, fs_resolve_path, fs_stat, fs_write_text};
use app_lib::wallpaper_engine::parser::parse_active_wallpaper;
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
    fs_write_text(nested.to_string_lossy().to_string(), "binbox ok".to_string()).unwrap();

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
