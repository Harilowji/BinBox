//! Tìm file ảnh nền của Windows để sinh bảng màu.
//!
//! Không dùng `SystemParametersInfo(SPI_GETDESKWALLPAPER)` vì hàm đó trả về đường dẫn rỗng
//! khi ảnh nền đến từ Spotlight hoặc slideshow — đúng hai trường hợp hay gặp nhất.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use tauri::{AppHandle, Manager};

const MAX_LOGO_BYTES: u64 = 25 * 1024 * 1024; // 25 MB
static LOGO_SEQ: AtomicU64 = AtomicU64::new(0);

/// Bản sao Windows tự tạo mỗi khi đổi ảnh nền. Không có phần mở rộng nhưng vẫn là ảnh hợp lệ.
/// Đây là chỗ duy nhất còn ảnh khi giá trị registry trỏ vào file đã bị xoá.
fn transcoded() -> Option<PathBuf> {
    let appdata = std::env::var_os("APPDATA")?;
    let p = Path::new(&appdata)
        .join("Microsoft")
        .join("Windows")
        .join("Themes")
        .join("TranscodedWallpaper");
    let is_valid = p.is_file() && std::fs::metadata(&p).map(|m| m.len() > 512).unwrap_or(false);
    is_valid.then_some(p)
}

#[cfg(target_os = "windows")]
fn from_registry() -> Option<PathBuf> {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;

    let key = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey("Control Panel\\Desktop")
        .ok()?;
    let raw: String = key.get_value("WallPaper").ok()?;
    if raw.trim().is_empty() {
        return None;
    }
    let p = PathBuf::from(raw);
    p.is_file().then_some(p)
}

#[cfg(not(target_os = "windows"))]
fn from_registry() -> Option<PathBuf> {
    None
}

/// Ảnh do người dùng (hoặc bài kiểm) chỉ định, thắng cả registry.
/// Nhờ nó kiểm được "đổi ảnh thì màu đổi" mà không phải sửa ảnh nền thật của máy.
fn from_env() -> Option<PathBuf> {
    let p = PathBuf::from(std::env::var_os("NONAME_WALLPAPER")?);
    p.is_file().then_some(p)
}

/// Đường dẫn ảnh nền hiện tại. Frontend đưa qua `convertFileSrc` rồi vẽ lên canvas để lượng tử hoá.
#[tauri::command]
pub fn wallpaper_path() -> Result<String, String> {
    from_env()
        .or_else(from_registry)
        .or_else(transcoded)
        .map(|p| p.to_string_lossy().into_owned())
        .ok_or_else(|| "Wallpaper not found".to_string())
}

#[cfg(windows)]
fn replace_logo_atomic(from: &Path, to: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
    };
    let from_w: Vec<u16> = from.as_os_str().encode_wide().chain(Some(0)).collect();
    let to_w: Vec<u16> = to.as_os_str().encode_wide().chain(Some(0)).collect();
    if unsafe { MoveFileExW(from_w.as_ptr(), to_w.as_ptr(), MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH) } == 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(not(windows))]
fn replace_logo_atomic(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::rename(from, to)
}

/// Mở hộp chọn ảnh của Windows trên background thread để không chặn UI/PTY.
/// Chỉ trả đường dẫn, tuyệt đối không đổi wallpaper Desktop.
#[tauri::command]
pub async fn wallpaper_pick() -> Option<String> {
    tauri::async_runtime::spawn_blocking(|| {
        rfd::FileDialog::new()
            .add_filter("Wallpaper images", &["png", "jpg", "jpeg", "webp", "bmp", "gif"])
            .pick_file()
            .map(|path| path.to_string_lossy().into_owned())
    })
    .await
    .ok()
    .flatten()
}

/// Chọn ảnh hiển thị thay logo ASCII ở panel sysfetch. Ảnh được sao chép nguyên tử vào
/// thư mục cấu hình của BinBox để việc di chuyển/xoá file gốc không làm mất logo đã lưu.
#[tauri::command]
pub async fn sysfetch_logo_pick(app: AppHandle) -> Result<Option<String>, String> {
    let logo_dir = app
        .path()
        .app_config_dir()
        .map_err(|error| error.to_string())?
        .join("assets");

    tauri::async_runtime::spawn_blocking(move || -> Result<Option<String>, String> {
        let Some(source) = rfd::FileDialog::new()
            .add_filter("Logo images", &["png", "jpg", "jpeg", "webp", "bmp", "gif"])
            .pick_file()
        else {
            return Ok(None);
        };

        let meta = std::fs::metadata(&source).map_err(|error| error.to_string())?;
        if !meta.is_file() {
            return Err("Selected logo path is not a file".to_string());
        }
        if meta.len() > MAX_LOGO_BYTES {
            return Err(format!(
                "Selected logo image exceeds {} MB limit",
                MAX_LOGO_BYTES / (1024 * 1024)
            ));
        }

        let extension = source
            .extension()
            .and_then(|value| value.to_str())
            .map(str::to_ascii_lowercase)
            .filter(|value| matches!(value.as_str(), "png" | "jpg" | "jpeg" | "webp" | "bmp" | "gif"))
            .ok_or_else(|| "Unsupported logo image format".to_string())?;
        std::fs::create_dir_all(&logo_dir).map_err(|error| error.to_string())?;

        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let seq = LOGO_SEQ.fetch_add(1, Ordering::Relaxed);
        let target = logo_dir.join(format!("sysfetch-logo-{stamp}-{seq}.{extension}"));
        let temporary = logo_dir.join(format!(".sysfetch-logo-{stamp}-{seq}.tmp"));
        std::fs::copy(&source, &temporary).map_err(|error| error.to_string())?;
        if let Err(error) = replace_logo_atomic(&temporary, &target) {
            let _ = std::fs::remove_file(&temporary);
            return Err(error.to_string());
        }
        if !target.is_file() {
            return Err("The selected logo could not be saved".to_string());
        }

        // Chỉ dọn các bản logo managed cũ sau khi bản mới đã được ghi thành công.
        if let Ok(entries) = std::fs::read_dir(&logo_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                let is_old_logo = path != target
                    && path.is_file()
                    && path
                        .file_name()
                        .and_then(|value| value.to_str())
                        .is_some_and(|name| name.starts_with("sysfetch-logo"));
                if is_old_logo {
                    let _ = std::fs::remove_file(path);
                }
            }
        }

        Ok(Some(target.to_string_lossy().into_owned()))
    })
    .await
    .map_err(|error| error.to_string())?
}

#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn validate_wallpaper_file(path: &Path) -> Result<u64, String> {
    if !path.is_file() {
        return Err(format!("returned path is not a file: {}", path.display()));
    }
    let size = std::fs::metadata(path)
        .map_err(|e| format!("failed to stat wallpaper file: {e}"))?
        .len();
    if size <= 1024 {
        return Err(format!("wallpaper file is too small ({size} bytes)"));
    }
    Ok(size)
}

#[cfg(test)]
mod tests {
    use super::validate_wallpaper_file;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn validate_wallpaper_accepts_valid_temp_file_and_rejects_small_or_missing() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("binbox_wallpaper_test_{nanos}"));
        fs::create_dir_all(&dir).unwrap();

        let valid_file = dir.join("valid_wallpaper.jpg");
        fs::write(&valid_file, vec![0xFFu8; 2048]).unwrap();
        assert_eq!(validate_wallpaper_file(&valid_file).unwrap(), 2048);

        let tiny_file = dir.join("tiny_wallpaper.jpg");
        fs::write(&tiny_file, vec![0xFFu8; 512]).unwrap();
        let tiny_err = validate_wallpaper_file(&tiny_file).unwrap_err();
        assert!(tiny_err.contains("too small"), "unexpected error: {tiny_err}");

        let missing_file = dir.join("missing.jpg");
        let missing_err = validate_wallpaper_file(&missing_file).unwrap_err();
        assert!(
            missing_err.contains("not a file"),
            "unexpected error: {missing_err}"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    /// C3 — máy nào cũng phải có ít nhất một trong hai nguồn: registry hoặc TranscodedWallpaper.
    /// Test này fail nghĩa là app sẽ rơi vào bảng màu dự phòng, không phải màu từ ảnh nền.
    #[test]
    #[ignore = "requires static OS wallpaper on host"]
    fn tim_duoc_anh_nen_co_that() {
        let p = super::wallpaper_path().expect("wallpaper not found");
        let path = std::path::Path::new(&p);
        let size = validate_wallpaper_file(path).unwrap();
        println!("wallpaper: {p} ({size} bytes)");
    }
}
