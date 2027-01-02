use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Manager};

const MAX_STATE_BYTES: usize = 8 * 1024 * 1024; // 8 MB
static STATE_TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct AppSavedState {
    pub layout: Option<serde_json::Value>,
    pub panels: Option<serde_json::Value>,
    pub focused: Option<String>,
    pub theme_opts: Option<serde_json::Value>,
    #[serde(default)]
    pub workspaces: Option<serde_json::Value>,
    #[serde(default)]
    pub active_workspace_id: Option<String>,
    #[serde(default)]
    pub background_settings: Option<serde_json::Value>,
}

fn get_state_file(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_config_dir()
        .map_err(|e| e.to_string())?;
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir.join("state.json"))
}

/// Replace the previous state without the Windows-specific `rename` failure when the
/// destination already exists. `MOVEFILE_WRITE_THROUGH` keeps the save durable before
/// the command resolves back to the frontend.
#[cfg(target_os = "windows")]
fn replace_state_file(from: &Path, to: &Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
    };

    let from_wide: Vec<u16> = from.as_os_str().encode_wide().chain(Some(0)).collect();
    let to_wide: Vec<u16> = to.as_os_str().encode_wide().chain(Some(0)).collect();
    let flags = MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH;
    if unsafe { MoveFileExW(from_wide.as_ptr(), to_wide.as_ptr(), flags) } == 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    Ok(())
}

#[cfg(not(target_os = "windows"))]
fn replace_state_file(from: &Path, to: &Path) -> Result<(), String> {
    fs::rename(from, to).map_err(|e| e.to_string())
}

/// Persist state atomically using a unique temporary file, `sync_all()`, and cleanup on failure
/// so overlapping saves never clobber each other and power loss cannot truncate `state.json`.
pub fn save_state_to_path(path: &Path, state: &AppSavedState) -> Result<(), String> {
    let parent = match path.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => {
            fs::create_dir_all(dir).map_err(|e| e.to_string())?;
            dir.to_path_buf()
        }
        _ => PathBuf::from("."),
    };
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("state.json");
    let seq = STATE_TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp_path = parent.join(format!(
        ".{file_name}.tmp.{}.{nanos}.{seq}",
        std::process::id()
    ));

    let json = serde_json::to_string_pretty(state).map_err(|e| e.to_string())?;
    if json.len() > MAX_STATE_BYTES {
        return Err(format!(
            "Saved workspace state exceeds maximum allowed size ({} MB)",
            MAX_STATE_BYTES / (1024 * 1024)
        ));
    }
    let write_res = (|| -> Result<(), String> {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp_path)
            .map_err(|e| e.to_string())?;
        file.write_all(json.as_bytes()).map_err(|e| e.to_string())?;
        file.sync_all().map_err(|e| e.to_string())?;
        drop(file);
        replace_state_file(&tmp_path, path)
    })();

    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    Ok(())
}

pub fn load_state_from_path(path: &Path) -> Result<Option<AppSavedState>, String> {
    if !path.is_file() {
        return Ok(None);
    }
    let meta = fs::metadata(path).map_err(|e| e.to_string())?;
    if meta.len() > MAX_STATE_BYTES as u64 {
        return Err(format!(
            "Saved workspace state file exceeds maximum allowed size ({} MB)",
            MAX_STATE_BYTES / (1024 * 1024)
        ));
    }
    let data = fs::read_to_string(path).map_err(|e| e.to_string())?;
    if data.trim().is_empty() {
        return Ok(None);
    }
    let state: AppSavedState = serde_json::from_str(&data).map_err(|e| e.to_string())?;
    Ok(Some(state))
}

#[tauri::command]
pub fn storage_save_state(app: AppHandle, state: AppSavedState) -> Result<(), String> {
    let path = get_state_file(&app)?;
    save_state_to_path(&path, &state)
}

#[tauri::command]
pub fn storage_load_state(app: AppHandle) -> Result<Option<AppSavedState>, String> {
    let path = get_state_file(&app)?;
    load_state_from_path(&path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_an_existing_state_file() {
        let unique = format!(
            "tethys-storage-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
        );
        let dir = std::env::temp_dir().join(unique);
        fs::create_dir_all(&dir).unwrap();
        let target = dir.join("state.json");
        let temporary = dir.join("state.tmp");
        fs::write(&target, "old state").unwrap();
        fs::write(&temporary, "new state").unwrap();

        replace_state_file(&temporary, &target).unwrap();

        assert_eq!(fs::read_to_string(&target).unwrap(), "new state");
        assert!(!temporary.exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn atomic_save_and_load_state_leaves_no_temp_files_and_handles_empty() {
        let unique = format!(
            "binbox-storage-atomic-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
        );
        let dir = std::env::temp_dir().join(unique);
        fs::create_dir_all(&dir).unwrap();
        let target = dir.join("state.json");

        assert!(load_state_from_path(&target).unwrap().is_none());

        fs::write(&target, "   \n  ").unwrap();
        assert!(load_state_from_path(&target).unwrap().is_none());

        let state = AppSavedState {
            layout: Some(serde_json::json!({ "kind": "leaf", "key": "p1" })),
            panels: Some(serde_json::json!([{ "key": "p1", "type": "terminal" }])),
            focused: Some("p1".to_string()),
            theme_opts: None,
            workspaces: None,
            active_workspace_id: Some("ws_1".to_string()),
            background_settings: None,
        };
        save_state_to_path(&target, &state).unwrap();
        save_state_to_path(&target, &state).unwrap();

        let loaded = load_state_from_path(&target).unwrap().expect("state must load");
        assert_eq!(loaded.focused.as_deref(), Some("p1"));
        assert_eq!(loaded.active_workspace_id.as_deref(), Some("ws_1"));

        let entries: Vec<String> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
            .collect();
        assert_eq!(entries, vec!["state.json"]);

        let _ = fs::remove_dir_all(&dir);
    }
}
