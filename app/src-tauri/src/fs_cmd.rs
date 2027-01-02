use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_READ_BYTES: u64 = 5 * 1024 * 1024; // 5 MB
const MAX_WRITE_BYTES: usize = 16 * 1024 * 1024; // 16 MB
static TEMP_FILE_SEQ: AtomicU64 = AtomicU64::new(0);

const ALLOWED_URL_SCHEMES: &[&str] = &["http", "https", "mailto"];
const BLOCKED_WINDOWS_EXTENSIONS: &[&str] = &[
    "ade",
    "adp",
    "appref-ms",
    "application",
    "bat",
    "chm",
    "cmd",
    "com",
    "cpl",
    "diagcab",
    "dll",
    "exe",
    "gadget",
    "hta",
    "img",
    "inf",
    "ins",
    "iso",
    "isp",
    "jar",
    "jnlp",
    "js",
    "jse",
    "library-ms",
    "lnk",
    "msc",
    "msh",
    "msh1",
    "msh2",
    "mshxml",
    "msi",
    "msp",
    "mst",
    "ocx",
    "pif",
    "ps1",
    "ps2",
    "psc1",
    "psc2",
    "psd1",
    "psm1",
    "reg",
    "scf",
    "scr",
    "searchconnector-ms",
    "settingcontent-ms",
    "theme",
    "themepack",
    "url",
    "vb",
    "vbe",
    "vbs",
    "vhd",
    "vhdx",
    "website",
    "wsf",
    "wsh",
];

#[derive(Debug, PartialEq, Eq)]
pub enum ExternalTarget {
    Url(String),
    LocalPath(String),
}

pub(crate) fn is_windows_drive_path(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.len() < 2 || !bytes[0].is_ascii_alphabetic() || bytes[1] != b':' {
        return false;
    }
    if bytes.len() == 2 {
        return true;
    }
    if bytes.len() >= 4 && bytes[2] == b'/' && bytes[3] == b'/' {
        return false;
    }
    bytes[2] == b'\\' || bytes[2] == b'/'
}

pub(crate) fn is_unc_path(s: &str) -> bool {
    let normalized = s.replace('/', "\\");
    normalized.starts_with(r"\\") || normalized.starts_with(r"\??\")
}

pub(crate) fn has_ntfs_ads_colon(path: &str) -> bool {
    let bytes = path.as_bytes();
    let start = if is_windows_drive_path(path) { 2 } else { 0 };
    bytes[start..].contains(&b':')
}

pub(crate) fn is_windows_reserved_device_part(part: &str) -> bool {
    let stem = part
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"))
        .is_some_and(|n| {
            matches!(
                n,
                "0" | "1"
                    | "2"
                    | "3"
                    | "4"
                    | "5"
                    | "6"
                    | "7"
                    | "8"
                    | "9"
                    | "\u{b9}"
                    | "\u{b2}"
                    | "\u{b3}"
            )
        })
}

pub(crate) fn check_no_windows_device(path: &str) -> Result<(), String> {
    let tail = if is_windows_drive_path(path) {
        path.get(2..).unwrap_or("")
    } else {
        path
    };
    for part in tail.split(['/', '\\']) {
        if !part.is_empty() && is_windows_reserved_device_part(part) {
            return Err(format!("Blocked Windows reserved device path component: {part}"));
        }
    }
    Ok(())
}

fn check_blocked_extension(path: &str) -> Result<(), String> {
    // Windows strips trailing dots and whitespace when resolving paths.
    let normalized = path.trim_end_matches(|c: char| c == '.' || c.is_whitespace());
    if let Some(ext) = Path::new(normalized)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
    {
        if BLOCKED_WINDOWS_EXTENSIONS.contains(&ext.as_str()) {
            return Err(format!("Blocked executable file extension: .{ext}"));
        }
    }
    Ok(())
}

pub fn validate_external_target(raw: &str) -> Result<ExternalTarget, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Empty path or URL".to_string());
    }
    if trimmed.chars().any(|c| c.is_control()) {
        return Err("Blocked control characters in target".to_string());
    }

    if is_unc_path(trimmed) {
        return Err(format!("Blocked UNC path: {trimmed}"));
    }

    if !is_windows_drive_path(trimmed) {
        if let Ok(url) = tauri::Url::parse(trimmed) {
            let scheme = url.scheme().to_ascii_lowercase();
            if ALLOWED_URL_SCHEMES.contains(&scheme.as_str()) {
                return Ok(ExternalTarget::Url(url.to_string()));
            }
            return Err(format!("Blocked URL scheme: {scheme}"));
        }
    }

    if has_ntfs_ads_colon(trimmed) {
        return Err(format!("Blocked NTFS alternate data stream path: {trimmed}"));
    }

    check_no_windows_device(trimmed)?;
    check_blocked_extension(trimmed)?;

    Ok(ExternalTarget::LocalPath(trimmed.to_string()))
}

pub fn validate_reveal_target(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Empty path".to_string());
    }
    if trimmed.chars().any(|c| c.is_control()) {
        return Err("Blocked control characters in path".to_string());
    }
    if is_unc_path(trimmed) {
        return Err(format!("Blocked UNC path: {trimmed}"));
    }
    if !is_windows_drive_path(trimmed) && tauri::Url::parse(trimmed).is_ok() {
        return Err("Cannot reveal URL in File Explorer".to_string());
    }
    if has_ntfs_ads_colon(trimmed) {
        return Err(format!("Blocked NTFS alternate data stream path: {trimmed}"));
    }
    check_no_windows_device(trimmed)?;
    Ok(trimmed.to_string())
}

#[cfg(windows)]
fn install_file_atomic(from: &Path, to: &Path, overwrite: bool) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
    };

    let from_w: Vec<u16> = from.as_os_str().encode_wide().chain(Some(0)).collect();
    let to_w: Vec<u16> = to.as_os_str().encode_wide().chain(Some(0)).collect();

    let flags = MOVEFILE_WRITE_THROUGH | if overwrite { MOVEFILE_REPLACE_EXISTING } else { 0 };
    let ok = unsafe { MoveFileExW(from_w.as_ptr(), to_w.as_ptr(), flags) };
    if ok == 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(not(windows))]
fn install_file_atomic(from: &Path, to: &Path, overwrite: bool) -> std::io::Result<()> {
    if overwrite {
        fs::rename(from, to)
    } else {
        fs::hard_link(from, to)?;
        fs::remove_file(from)
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct FileStat {
    pub size_bytes: u64,
    pub modified_ms: u64,
    pub is_file: bool,
}

#[tauri::command]
pub fn fs_read_text(path: String) -> Result<String, String> {
    let safe_path = validate_reveal_target(&path)?;
    let p = Path::new(&safe_path);
    let file = fs::File::open(p).map_err(|e| format!("Could not open file '{safe_path}': {e}"))?;
    let meta = file
        .metadata()
        .map_err(|e| format!("Could not inspect file '{safe_path}': {e}"))?;
    if !meta.is_file() {
        return Err(format!("Not a regular file: '{safe_path}'"));
    }
    if meta.len() > MAX_READ_BYTES {
        return Err(format!(
            "File is too large to preview directly (> {} MB)",
            MAX_READ_BYTES / (1024 * 1024)
        ));
    }

    let mut buf = Vec::with_capacity(meta.len().min(MAX_READ_BYTES) as usize);
    file.take(MAX_READ_BYTES + 1)
        .read_to_end(&mut buf)
        .map_err(|e| format!("Could not read file: {e}"))?;

    if buf.len() as u64 > MAX_READ_BYTES {
        return Err(format!(
            "File is too large to preview directly (> {} MB)",
            MAX_READ_BYTES / (1024 * 1024)
        ));
    }

    if buf.contains(&0) {
        return Err("Binary files cannot be previewed as text".to_string());
    }
    String::from_utf8(buf).map_err(|e| format!("Could not read UTF-8 content: {e}"))
}

pub fn validate_write_path(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Empty path".to_string());
    }
    if raw != trimmed || raw.chars().any(|c| c.is_control()) {
        return Err("Blocked control characters or outer whitespace in path".to_string());
    }
    if is_unc_path(trimmed) {
        return Err(format!("Blocked UNC path: {trimmed}"));
    }
    if has_ntfs_ads_colon(trimmed) {
        return Err(format!("Blocked NTFS alternate data stream path: {trimmed}"));
    }
    // Do not let Win32 reinterpret aliases, device names or drive-relative paths.
    let tail = if is_windows_drive_path(raw) {
        raw.get(3..).ok_or("Missing file name")?
    } else {
        #[cfg(windows)]
        if raw.starts_with(['/', '\\']) {
            return Err("Missing drive letter".to_string());
        }
        raw
    };
    if tail.is_empty() || tail.ends_with(['/', '\\']) {
        return Err("Missing file name".to_string());
    }
    for part in tail.split(['/', '\\']) {
        if is_windows_reserved_device_part(part)
            || part.ends_with(['.', ' '])
            || part.contains(['<', '>', '"', '|', '?', '*'])
        {
            return Err(format!("Invalid Windows path component: {part}"));
        }
    }
    Ok(raw.to_string())
}

#[tauri::command]
pub fn fs_write_text(path: String, content: String, overwrite: Option<bool>) -> Result<(), String> {
    if content.len() > MAX_WRITE_BYTES {
        return Err(format!(
            "Content exceeds maximum allowed file write size ({} MB)",
            MAX_WRITE_BYTES / (1024 * 1024)
        ));
    }
    let safe_path = validate_write_path(&path)?;
    let p = Path::new(&safe_path);
    let name = p.file_name().ok_or("Missing file name")?;
    let parent = p.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));

    // Verify existing ancestor is local BEFORE creating subdirectories, preventing creation
    // across a symlink or junction that points to a remote UNC share.
    #[cfg(windows)]
    {
        let mut cursor = Some(parent);
        while let Some(anc) = cursor {
            if anc.exists() {
                let canon_anc = anc.canonicalize().map_err(|e| e.to_string())?;
                if !is_windows_drive_path(&clean(&canon_anc)) {
                    return Err("Blocked non-local write directory".to_string());
                }
                break;
            }
            cursor = anc.parent().filter(|q| !q.as_os_str().is_empty());
        }
    }

    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    // Keep the canonical extended prefix for MoveFileExW beyond MAX_PATH.
    let parent_dir = parent.canonicalize().map_err(|e| e.to_string())?;
    #[cfg(windows)]
    if !is_windows_drive_path(&clean(&parent_dir)) {
        return Err("Blocked non-local write directory".to_string());
    }
    let destination = parent_dir.join(name);
    if destination.is_dir() {
        return Err("Cannot overwrite a directory with a text file".to_string());
    }
    let overwrite = overwrite.unwrap_or(false);
    let seq = TEMP_FILE_SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp_path = parent_dir.join(format!(
        ".binbox.tmp.{}.{nanos}.{seq}",
        std::process::id()
    ));

    let mut tmp_file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp_path)
        .map_err(|e| format!("Could not create temporary file: {e}"))?;
    let write_res = (|| -> std::io::Result<()> {
        tmp_file.write_all(content.as_bytes())?;
        tmp_file.sync_all()?;
        drop(tmp_file);
        install_file_atomic(&tmp_path, &destination, overwrite)
    })();

    if let Err(e) = write_res {
        let _ = fs::remove_file(&tmp_path);
        if !overwrite && e.kind() == std::io::ErrorKind::AlreadyExists {
            return Err("FILE_EXISTS".to_string());
        }
        return Err(format!("Could not write file: {e}"));
    }

    Ok(())
}

#[tauri::command]
pub fn fs_stat(path: String) -> Result<FileStat, String> {
    validate_reveal_target(&path)?;
    let p = Path::new(&path);
    let meta = fs::metadata(p).map_err(|e| e.to_string())?;
    let modified_ms = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);

    Ok(FileStat {
        size_bytes: meta.len(),
        modified_ms,
        is_file: meta.is_file(),
    })
}

/// Validates a local path (and its canonical symlink target if it exists) before handing
/// it to the OS shell opener so a benign-looking symlink cannot launch an executable or UNC target.
pub fn validate_external_local_open(local_path: &str) -> Result<String, String> {
    let path = Path::new(local_path);
    if path.exists() {
        let canonical = path.canonicalize().map_err(|e| e.to_string())?;
        let cleaned = clean(&canonical);
        match validate_external_target(&cleaned)? {
            ExternalTarget::LocalPath(validated) => return Ok(validated),
            ExternalTarget::Url(_) => {
                return Err("Resolved path unexpectedly parsed as URL".to_string());
            }
        }
    }
    Ok(local_path.to_string())
}

#[tauri::command]
pub fn fs_open_external(app: tauri::AppHandle, path: String) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    match validate_external_target(&path)? {
        ExternalTarget::Url(url) => app
            .opener()
            .open_url(url, None::<&str>)
            .map_err(|e| e.to_string()),
        ExternalTarget::LocalPath(local_path) => {
            let safe_local = validate_external_local_open(&local_path)?;
            app.opener()
                .open_path(safe_local, None::<&str>)
                .map_err(|e| e.to_string())
        }
    }
}

/// Mở File Explorer của Windows và **chọn sẵn** mục này, khác với `fs_open_external` —
/// cái kia gọi tới trình mặc định của loại tệp, tức là bấm vào một `.ts` sẽ mở editor.
#[tauri::command]
pub fn fs_reveal(app: tauri::AppHandle, path: String) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let safe_path = validate_reveal_target(&path)?;
    app.opener()
        .reveal_item_in_dir(safe_path)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn fs_resolve_path(base: Option<String>, target: String) -> Result<String, String> {
    let raw_target = target.trim().trim_matches(|c| c == '\'' || c == '"');
    validate_reveal_target(raw_target)?;
    let target_path = Path::new(raw_target);

    let candidate = if target_path.is_absolute() {
        target_path.to_path_buf()
    } else if let Some(ref b) = base {
        validate_reveal_target(b)?;
        Path::new(b).join(target_path)
    } else {
        std::env::current_dir()
            .unwrap_or_default()
            .join(target_path)
    };

    if candidate.exists() {
        let canonical = candidate.canonicalize().map_err(|e| e.to_string())?;
        validate_reveal_target(&clean(&canonical))
    } else {
        Err(format!("File does not exist: {}", candidate.display()))
    }
}

#[derive(Debug, Serialize)]
pub struct DirEntryInfo {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size_bytes: u64,
    pub modified_ms: u64,
}

#[derive(Debug, Serialize)]
pub struct DirListing {
    /// Đường dẫn đã chuẩn hoá của chính thư mục đang xem.
    pub path: String,
    /// `None` khi đang ở gốc ổ đĩa — explorer dùng nó để tắt nút "lên trên".
    pub parent: Option<String>,
    pub entries: Vec<DirEntryInfo>,
}

fn clean(p: &Path) -> String {
    let s = p.to_string_lossy().to_string();
    if let Some(unc) = s.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{unc}");
    }
    s.strip_prefix(r"\\?\").unwrap_or(&s).to_string()
}

/// Liệt kê một thư mục cho panel Explorer.
///
/// Thư mục xếp trước file, mỗi nhóm sắp theo tên không phân biệt hoa thường — đúng thứ tự
/// mà file manager nào cũng dùng, để mắt không phải tự sắp lại.
#[tauri::command]
pub fn fs_list_dir(
    path: Option<String>,
    show_hidden: Option<bool>,
) -> Result<DirListing, String> {
    let dir = match path {
        Some(p) if !p.trim().is_empty() => PathBuf::from(validate_reveal_target(&p)?),
        _ => std::env::current_dir().map_err(|e| e.to_string())?,
    };

    let dir = dir
        .canonicalize()
        .map_err(|e| format!("Could not access directory '{}': {e}", dir.display()))?;
    validate_reveal_target(&clean(&dir))?;
    if !dir.is_dir() {
        return Err(format!("Not a directory: {}", clean(&dir)));
    }

    let include_hidden = show_hidden.unwrap_or(false);
    let mut entries: Vec<DirEntryInfo> = Vec::new();
    for item in fs::read_dir(&dir).map_err(|e| e.to_string())? {
        let Ok(item) = item else { continue };
        let name = item.file_name().to_string_lossy().to_string();
        // Ẩn file dot theo mặc định: thư mục dự án nào cũng đầy .git/.vscode.
        if !include_hidden && name.starts_with('.') {
            continue;
        }
        let meta = match item.metadata() {
            Ok(m) => m,
            Err(_) => continue,
        };
        #[cfg(windows)]
        if !include_hidden {
            use std::os::windows::fs::MetadataExt;
            const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
            const FILE_ATTRIBUTE_SYSTEM: u32 = 0x4;
            if (meta.file_attributes() & (FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM)) != 0 {
                continue;
            }
        }
        let modified_ms = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        entries.push(DirEntryInfo {
            name,
            path: clean(&item.path()),
            is_dir: meta.is_dir(),
            size_bytes: if meta.is_dir() { 0 } else { meta.len() },
            modified_ms,
        });
    }

    entries.sort_by_cached_key(|e| (!e.is_dir, e.name.to_lowercase()));

    Ok(DirListing {
        path: clean(&dir),
        parent: dir.parent().map(clean),
        entries,
    })
}

/// Thư mục làm việc hiện tại — điểm xuất phát mặc định của Explorer.
#[tauri::command]
pub fn fs_cwd() -> String {
    std::env::current_dir().map(|p| clean(&p)).unwrap_or_default()
}

#[derive(Debug, Serialize)]
pub struct DriveInfo {
    /// Gốc ổ đĩa dạng `"D:\\"` — dùng thẳng được cho `fs_list_dir`.
    pub letter: String,
    /// Tên volume (vd. "Windows", "Data"). Rỗng nếu ổ chưa đặt tên hoặc không đọc được
    /// (ổ CD-ROM trống, ổ mạng ngắt kết nối...).
    pub label: String,
    /// "fixed" | "removable" | "network" | "cdrom" | "ramdisk" | "unknown".
    pub kind: String,
}

#[cfg(windows)]
fn list_drives_sync() -> Vec<DriveInfo> {
    use windows_sys::Win32::Storage::FileSystem::{
        GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
    };
    use windows_sys::Win32::System::WindowsProgramming::{
        DRIVE_CDROM, DRIVE_FIXED, DRIVE_RAMDISK, DRIVE_REMOTE, DRIVE_REMOVABLE,
    };

    let mask = unsafe { GetLogicalDrives() };
    let mut drives = Vec::new();

    for i in 0..26u32 {
        if mask & (1 << i) == 0 {
            continue;
        }
        let letter = (b'A' + i as u8) as char;
        let root: Vec<u16> = format!("{letter}:\\")
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();

        let drive_type = unsafe { GetDriveTypeW(root.as_ptr()) };
        let kind = match drive_type {
            DRIVE_FIXED => "fixed",
            DRIVE_REMOVABLE => "removable",
            DRIVE_REMOTE => "network",
            DRIVE_CDROM => "cdrom",
            DRIVE_RAMDISK => "ramdisk",
            _ => "unknown",
        };

        // Avoid blocking for 20-30s querying volume labels on disconnected network/optical drives.
        let label = if drive_type == DRIVE_REMOTE || drive_type == DRIVE_CDROM {
            String::new()
        } else {
            let mut name_buf = [0u16; 128];
            let ok = unsafe {
                GetVolumeInformationW(
                    root.as_ptr(),
                    name_buf.as_mut_ptr(),
                    name_buf.len() as u32,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    0,
                )
            };
            if ok != 0 {
                let len = name_buf.iter().position(|&c| c == 0).unwrap_or(0);
                String::from_utf16_lossy(&name_buf[..len])
            } else {
                String::new()
            }
        };

        drives.push(DriveInfo {
            letter: format!("{letter}:\\"),
            label,
            kind: kind.to_string(),
        });
    }

    drives
}

#[cfg(not(windows))]
fn list_drives_sync() -> Vec<DriveInfo> {
    Vec::new()
}

/// Liệt kê các ổ đĩa đang gắn — nguồn cho dropdown chọn ổ trong Explorer.
///
/// Chạy bất đồng bộ trên worker thread để không bao giờ chặn luồng UI chính.
#[tauri::command]
pub async fn fs_list_drives() -> Vec<DriveInfo> {
    tauri::async_runtime::spawn_blocking(list_drives_sync)
        .await
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_test_dir(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("binbox_fs_test_{name}_{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn clean_strips_extended_prefix() {
        assert_eq!(clean(Path::new(r"\\?\C:\Users\Shadow")), r"C:\Users\Shadow");
        assert_eq!(clean(Path::new(r"C:\Users\Shadow")), r"C:\Users\Shadow");
    }

    #[test]
    fn write_read_stat_and_resolve_roundtrip() {
        let dir = temp_test_dir("roundtrip");
        let file = dir.join("nested").join("hello.txt");
        fs_write_text(file.to_string_lossy().to_string(), "hello binbox".to_string(), None).unwrap();

        let text = fs_read_text(file.to_string_lossy().to_string()).unwrap();
        assert_eq!(text, "hello binbox");

        let stat = fs_stat(file.to_string_lossy().to_string()).unwrap();
        assert!(stat.is_file);
        assert_eq!(stat.size_bytes, 12);

        let resolved = fs_resolve_path(
            Some(dir.to_string_lossy().to_string()),
            "'nested/hello.txt'".to_string(),
        )
        .unwrap();
        assert!(resolved.ends_with("hello.txt"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn list_dir_sorts_dirs_first_and_respects_show_hidden() {
        let dir = temp_test_dir("listdir");
        fs::create_dir_all(dir.join("zebra_dir")).unwrap();
        fs::create_dir_all(dir.join(".hidden_dir")).unwrap();
        fs::write(dir.join("alpha.txt"), b"a").unwrap();
        fs::write(dir.join(".env"), b"SECRET=1").unwrap();

        let listing_default = fs_list_dir(Some(dir.to_string_lossy().to_string()), None).unwrap();
        let names_default: Vec<&str> = listing_default
            .entries
            .iter()
            .map(|e| e.name.as_str())
            .collect();
        assert_eq!(names_default, vec!["zebra_dir", "alpha.txt"]);
        assert!(listing_default.entries[0].is_dir);
        assert!(!listing_default.entries[1].is_dir);

        let listing_false =
            fs_list_dir(Some(dir.to_string_lossy().to_string()), Some(false)).unwrap();
        let names_false: Vec<&str> = listing_false
            .entries
            .iter()
            .map(|e| e.name.as_str())
            .collect();
        assert_eq!(names_false, vec!["zebra_dir", "alpha.txt"]);

        let listing_true =
            fs_list_dir(Some(dir.to_string_lossy().to_string()), Some(true)).unwrap();
        let names_true: Vec<&str> = listing_true
            .entries
            .iter()
            .map(|e| e.name.as_str())
            .collect();
        assert_eq!(
            names_true,
            vec![".hidden_dir", "zebra_dir", ".env", "alpha.txt"]
        );

        let missing = fs_list_dir(
            Some(dir.join("nonexistent_subdir").to_string_lossy().to_string()),
            None,
        );
        assert!(missing.is_err());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn atomic_write_overwrites_existing_file_cleanly() {
        let dir = temp_test_dir("atomic_overwrite");
        let file = dir.join("config.txt");

        fs_write_text(file.to_string_lossy().to_string(), "v1".to_string(), None).unwrap();
        assert_eq!(fs_read_text(file.to_string_lossy().to_string()).unwrap(), "v1");

        fs_write_text(file.to_string_lossy().to_string(), "v2-updated".to_string(), Some(true)).unwrap();
        assert_eq!(
            fs_read_text(file.to_string_lossy().to_string()).unwrap(),
            "v2-updated"
        );

        // No leftover temp files in directory
        let remaining: Vec<String> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
            .collect();
        assert_eq!(remaining, vec!["config.txt"]);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn read_text_rejects_oversized_file() {
        let dir = temp_test_dir("oversized");
        let file = dir.join("big.txt");
        let oversized = vec![b'a'; (MAX_READ_BYTES as usize) + 1];
        fs::write(&file, oversized).unwrap();

        let res = fs_read_text(file.to_string_lossy().to_string());
        assert!(res.is_err());
        assert!(res.unwrap_err().contains("too large"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn validate_external_target_allows_safe_urls_and_local_files() {
        assert_eq!(
            validate_external_target("https://example.com/docs").unwrap(),
            ExternalTarget::Url("https://example.com/docs".to_string())
        );
        assert_eq!(
            validate_external_target("http://localhost:3000").unwrap(),
            ExternalTarget::Url("http://localhost:3000/".to_string())
        );
        assert_eq!(
            validate_external_target("mailto:dev@example.com").unwrap(),
            ExternalTarget::Url("mailto:dev@example.com".to_string())
        );
        assert_eq!(
            validate_external_target(r"C:\Users\Shadow\notes.md").unwrap(),
            ExternalTarget::LocalPath(r"C:\Users\Shadow\notes.md".to_string())
        );
    }

    #[test]
    fn validate_external_target_blocks_unsafe_schemes_unc_and_executables() {
        for blocked_scheme in [
            "file:///C:/Windows/win.ini",
            "javascript:alert(1)",
            "ftp://example.com/file",
            "ms-msdt:/id",
        ] {
            assert!(
                validate_external_target(blocked_scheme).is_err(),
                "expected scheme to be blocked: {blocked_scheme}"
            );
        }

        for unc in [
            r"\\server\share\doc.txt",
            "//server/share/doc.txt",
            r"\\?\UNC\server\share\doc.txt",
        ] {
            assert!(
                validate_external_target(unc).is_err(),
                "expected UNC path to be blocked: {unc}"
            );
        }

        for exec in [
            r"C:\Tools\app.exe",
            r"C:\Tools\run.BAT",
            r"C:\Tools\script.cmd",
            r"C:\Tools\old.com",
            r"C:\Tools\setup.msi",
            r"C:\Tools\deploy.ps1",
            r"C:\Tools\macro.vbs",
            r"C:\Tools\macro.vbe",
            r"C:\Tools\payload.js",
            r"C:\Tools\payload.jse",
            r"C:\Tools\runner.wsf",
            r"C:\Tools\link.url",
            r"C:\Tools\shortcut.lnk",
            r"C:\Tools\screen.scr",
            r"C:\Tools\evil.hta",
            r"C:\Tools\sneaky.exe.",
            "C:\\Tools\\sneaky.exe . ",
            r"C:\Tools\sneaky.exe::$DATA",
            r"C:\Tools\note.txt:evil.exe",
        ] {
            assert!(
                validate_external_target(exec).is_err(),
                "expected executable or ADS to be blocked: {exec}"
            );
        }

        assert!(validate_reveal_target(r"C:\Users\Shadow\notes.md").is_ok());
        assert!(validate_reveal_target(r"\\server\share\notes.md").is_err());
        assert!(validate_reveal_target("https://example.com").is_err());
        assert!(validate_reveal_target(r"C:\Users\Shadow\notes.md:stream").is_err());
    }
}
