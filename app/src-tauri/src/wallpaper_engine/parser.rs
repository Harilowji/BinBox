use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::{Component, Path, PathBuf};

/// Upper bound for extracted PKGV video entries so malformed archives cannot fill disk.
const MAX_PKG_VIDEO_BYTES: u64 = 256 * 1024 * 1024;
/// Upper bound for Wallpaper Engine `config.json` reads.
const MAX_WE_CONFIG_BYTES: u64 = 16 * 1024 * 1024;

/// Resolve a relative path from untrusted `project.json` strictly within `base_dir`.
/// Rejects UNC paths, absolute/drive paths, `..` traversal, and symlink escapes.
fn resolve_contained_path(base_dir: &Path, raw_rel: &str) -> Option<PathBuf> {
    let trimmed = raw_rel.trim();
    if trimmed.is_empty()
        || trimmed.chars().any(|c| c.is_control())
        || trimmed.starts_with(r"\\")
        || trimmed.starts_with("//")
    {
        return None;
    }

    let normalized = trimmed.replace('\\', "/");
    let rel_path = Path::new(&normalized);
    if rel_path.is_absolute() {
        return None;
    }
    for comp in rel_path.components() {
        match comp {
            Component::Normal(_) | Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }

    let candidate = base_dir.join(rel_path);
    if !candidate.is_file() {
        return None;
    }
    let canon_base = base_dir.canonicalize().ok()?;
    let canon_target = candidate.canonicalize().ok()?;
    canon_target.starts_with(&canon_base).then_some(canon_target)
}

fn sanitize_pkg_filename(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let collapsed = cleaned.replace("..", "_");
    let trimmed = collapsed.trim_matches(|c: char| c == '.' || c == '_');
    if trimmed.is_empty() {
        "entry.bin".to_string()
    } else {
        trimmed.chars().take(120).collect()
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct WeWallpaperInfo {
    pub title: Option<String>,
    pub wallpaper_type: String, // "video" | "image" | "scene" | "unknown"
    pub media_path: String,
    pub is_video: bool,
    pub thumbnail_path: Option<String>,
}

#[derive(Debug, Clone)]
pub struct PkgEntry {
    pub name: String,
    pub offset: u32,
    pub size: u32,
}

/// Đọc và phân tích file `config.json` của Wallpaper Engine để xác định wallpaper đang kích hoạt.
pub fn parse_active_wallpaper(
    config_path: &Path,
    cache_dir: &Path,
) -> Result<WeWallpaperInfo, String> {
    let meta = std::fs::metadata(config_path)
        .map_err(|e| format!("Failed to stat WE config.json: {e}"))?;
    if meta.len() > MAX_WE_CONFIG_BYTES {
        return Err(format!(
            "WE config.json exceeds maximum supported size ({} MB)",
            MAX_WE_CONFIG_BYTES / (1024 * 1024)
        ));
    }
    let content = std::fs::read_to_string(config_path)
        .map_err(|e| format!("Failed to read WE config.json: {e}"))?;

    let json: serde_json::Value = serde_json::from_str(&content)
        .map_err(|e| format!("Failed to parse WE config.json: {e}"))?;

    let file_str = extract_wallpaper_file_from_json(&json)
        .ok_or_else(|| "No active wallpaper file found in Wallpaper Engine config".to_string())?;
    let safe_file = crate::fs_cmd::validate_reveal_target(&file_str)
        .map_err(|e| format!("Rejected unsafe wallpaper path in WE config.json: {e}"))?;

    let mut target_path = PathBuf::from(&safe_file);
    if !target_path.is_file() {
        // Có thể đường dẫn dùng forward slash hoặc relative
        let normalized = safe_file.replace('/', "\\");
        let alt = PathBuf::from(normalized);
        if alt.is_file() {
            target_path = alt;
        } else {
            return Err(format!("Wallpaper file does not exist: {safe_file}"));
        }
    }

    resolve_wallpaper_target(&target_path, cache_dir)
}

/// Trích xuất trường `file` từ cấu trúc JSON của Wallpaper Engine.
/// Thuật toán duyệt qua toàn bộ profiles người dùng tương thích chính xác với WESyncServer.js.
fn extract_wallpaper_file_from_json(json: &serde_json::Value) -> Option<String> {
    // 1. Duyệt qua tất cả profile người dùng (e.g. "Shadow", "steamuser", "Default"...)
    if let Some(root_obj) = json.as_object() {
        for (key, val) in root_obj {
            if key.starts_with('?') {
                continue;
            }

            // Case 1A: [profile].general.wallpaperconfig.selectedwallpapers
            if let Some(selected) = val
                .get("general")
                .and_then(|g| g.get("wallpaperconfig"))
                .and_then(|wc| wc.get("selectedwallpapers"))
                .and_then(|sw| sw.as_object())
            {
                for (_monitor_id, config_val) in selected {
                    if let Some(file) = config_val.get("file").and_then(|f| f.as_str()) {
                        if !file.trim().is_empty() {
                            return Some(file.trim().to_string());
                        }
                    }
                }
            }

            // Case 1B: [profile].wallpaperconfig.selectedwallpapers
            if let Some(selected) = val
                .get("wallpaperconfig")
                .and_then(|wc| wc.get("selectedwallpapers"))
                .and_then(|sw| sw.as_object())
            {
                for (_monitor_id, config_val) in selected {
                    if let Some(file) = config_val.get("file").and_then(|f| f.as_str()) {
                        if !file.trim().is_empty() {
                            return Some(file.trim().to_string());
                        }
                    }
                }
            }

            // Case 1C: [profile].general.wallpaperconfigrecent (dự phòng wallpaper gần nhất)
            if let Some(recent_list) = val
                .get("general")
                .and_then(|g| g.get("wallpaperconfigrecent"))
                .and_then(|r| r.as_array())
            {
                for recent in recent_list {
                    if let Some(file) = recent
                        .get("config")
                        .and_then(|c| c.get("selectedwallpapers"))
                        .and_then(|sw| sw.as_object())
                        .and_then(|obj| {
                            obj.values().find_map(|v| v.get("file").and_then(|f| f.as_str()))
                        })
                    {
                        if !file.trim().is_empty() {
                            return Some(file.trim().to_string());
                        }
                    }
                }
            }
        }
    }

    // 2. Thử trực tiếp ở root level
    if let Some(selected) = json
        .get("wallpaperconfig")
        .or_else(|| json.get("general").and_then(|g| g.get("wallpaperconfig")))
        .and_then(|wc| wc.get("selectedwallpapers"))
        .and_then(|sw| sw.as_object())
    {
        for (_monitor_id, config_val) in selected {
            if let Some(file) = config_val.get("file").and_then(|f| f.as_str()) {
                if !file.trim().is_empty() {
                    return Some(file.trim().to_string());
                }
            }
        }
    }

    // 3. Dự phòng: root `wallpaperconfigrecent`
    if let Some(recent_list) = json
        .get("wallpaperconfigrecent")
        .and_then(|r| r.as_array())
    {
        for recent in recent_list {
            if let Some(file) = recent
                .get("config")
                .and_then(|c| c.get("selectedwallpapers"))
                .and_then(|sw| sw.as_object())
                .and_then(|obj| {
                    obj.values().find_map(|v| v.get("file").and_then(|f| f.as_str()))
                })
            {
                if !file.trim().is_empty() {
                    return Some(file.trim().to_string());
                }
            }
        }
    }

    None
}

/// Tính mã băm định danh ngắn từ đường dẫn để lưu cache ổn định
fn hash_path(path: &Path) -> String {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    path.to_string_lossy().hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

/// Ghi file nhị phân nguyên tử bằng tệp tạm định danh duy nhất + đổi tên nguyên tử
/// để tránh hỏng cache khi hai tác vụ Wallpaper Engine chạy đồng thời.
fn write_file_atomic(target: &Path, data: &[u8]) -> Result<(), String> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    if let Some(parent) = target.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = target.with_extension(format!("part.{}.{seq}", std::process::id()));
    let res = (|| -> std::io::Result<()> {
        std::fs::write(&tmp, data)?;
        replace_file_atomic(&tmp, target)
    })();
    if let Err(err) = res {
        let _ = std::fs::remove_file(&tmp);
        return Err(err.to_string());
    }
    Ok(())
}

#[cfg(windows)]
fn replace_file_atomic(from: &Path, to: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
    };
    let from_w: Vec<u16> = from.as_os_str().encode_wide().chain(Some(0)).collect();
    let to_w: Vec<u16> = to.as_os_str().encode_wide().chain(Some(0)).collect();
    let ok = unsafe {
        MoveFileExW(
            from_w.as_ptr(),
            to_w.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    };
    if ok == 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(not(windows))]
fn replace_file_atomic(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::rename(from, to)
}

/// Trích xuất ảnh PNG hoặc JPEG HD/4K nhúng trong texture file (.tex) của Scene Wallpaper.
/// Thuật toán chính xác từ WESyncServer.js (lines 180-280).
fn carve_embedded_image<R: Read + Seek>(
    reader: &mut R,
    data_start: u64,
    entry: &PkgEntry,
    cache_dir: &Path,
    pkg_hash: &str,
) -> Option<PathBuf> {
    let cached_png = cache_dir.join(format!("{pkg_hash}_hd.png"));
    if cached_png.is_file() && cached_png.metadata().map(|m| m.len() > 0).unwrap_or(false) {
        return Some(cached_png);
    }
    let cached_jpg = cache_dir.join(format!("{pkg_hash}_hd.jpg"));
    if cached_jpg.is_file() && cached_jpg.metadata().map(|m| m.len() > 0).unwrap_or(false) {
        return Some(cached_jpg);
    }

    // Giới hạn kích thước texture tối đa 64MB để bảo toàn RAM
    if entry.size == 0 || entry.size > 64 * 1024 * 1024 {
        return None;
    }

    let pos = data_start.checked_add(entry.offset as u64)?;
    if reader.seek(SeekFrom::Start(pos)).is_err() {
        return None;
    }

    let mut buf = vec![0u8; entry.size as usize];
    if reader.read_exact(&mut buf).is_err() {
        return None;
    }

    // 1. Tìm cấu trúc ảnh PNG gốc (\x89PNG\r\n\x1a\n ... IEND\xaeB`\x82)
    const PNG_HEADER: &[u8] = b"\x89PNG\r\n\x1a\n";
    const PNG_IEND: &[u8] = b"IEND\xaeB`\x82";
    if let Some(png_start) = buf.windows(PNG_HEADER.len()).position(|w| w == PNG_HEADER) {
        if let Some(iend_rel) = buf[png_start..].windows(PNG_IEND.len()).position(|w| w == PNG_IEND) {
            let png_end = png_start + iend_rel + PNG_IEND.len();
            let png_data = &buf[png_start..png_end];
            if write_file_atomic(&cached_png, png_data).is_ok() {
                return Some(cached_png);
            }
        }
    }

    // 2. Tìm cấu trúc ảnh JPEG gốc (\xff\xd8\xff ... \xff\xd9 cuối cùng để không cắt nhầm EXIF thumbnail)
    const JPG_HEADER: &[u8] = b"\xff\xd8\xff";
    const JPG_EOI: &[u8] = b"\xff\xd9";
    if let Some(jpg_start) = buf.windows(JPG_HEADER.len()).position(|w| w == JPG_HEADER) {
        if let Some(eoi_rel) = buf[jpg_start..].windows(JPG_EOI.len()).rposition(|w| w == JPG_EOI) {
            let jpg_end = jpg_start + eoi_rel + JPG_EOI.len();
            let jpg_data = &buf[jpg_start..jpg_end];
            if write_file_atomic(&cached_jpg, jpg_data).is_ok() {
                return Some(cached_jpg);
            }
        }
    }

    None
}

/// Xử lý tệp wallpaper mục tiêu: phân loại video, scene .pkg, hoặc ảnh tĩnh
pub fn resolve_wallpaper_target(
    target_path: &Path,
    cache_dir: &Path,
) -> Result<WeWallpaperInfo, String> {
    resolve_wallpaper_target_inner(target_path, cache_dir, true)
}

fn resolve_wallpaper_target_inner(
    target_path: &Path,
    cache_dir: &Path,
    allow_project_json: bool,
) -> Result<WeWallpaperInfo, String> {
    let parent_dir = target_path.parent().unwrap_or(target_path);
    let title = read_project_title(parent_dir).or_else(|| {
        target_path
            .file_stem()
            .and_then(|s| s.to_str())
            .map(|s| s.to_string())
    });

    let ext = target_path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    // 1. Trường hợp Wallpaper dạng Video (.mp4 / .webm)
    if ext == "mp4" || ext == "webm" {
        let thumbnail_path = find_companion_thumbnail(parent_dir);
        return Ok(WeWallpaperInfo {
            title,
            wallpaper_type: "video".to_string(),
            media_path: target_path.to_string_lossy().to_string(),
            is_video: true,
            thumbnail_path,
        });
    }

    // 2. Trường hợp Wallpaper dạng Scene đóng gói (.pkg)
    if ext == "pkg" {
        return parse_pkg_wallpaper(target_path, parent_dir, cache_dir, title);
    }

    // 3. Nếu rawPath không phải đuôi .pkg nhưng trong thư mục có scene.pkg hoặc gifscene.pkg (tương tự WESyncServer.js lines 322-337)
    let scene_pkg = parent_dir.join("scene.pkg");
    if scene_pkg.is_file() {
        return parse_pkg_wallpaper(&scene_pkg, parent_dir, cache_dir, title);
    }
    let gifscene_pkg = parent_dir.join("gifscene.pkg");
    if gifscene_pkg.is_file() {
        return parse_pkg_wallpaper(&gifscene_pkg, parent_dir, cache_dir, title);
    }

    // 4. Trường hợp Wallpaper dạng Ảnh tĩnh (.jpg / .jpeg / .png / .webp / .gif)
    if matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp" | "gif") {
        let path_str = target_path.to_string_lossy().to_string();
        return Ok(WeWallpaperInfo {
            title,
            wallpaper_type: "image".to_string(),
            media_path: path_str.clone(),
            is_video: false,
            thumbnail_path: Some(path_str),
        });
    }

    // 5. Nếu file là `project.json` (chặn đệ quy vòng khi project.json tự trỏ vào chính nó)
    if allow_project_json
        && target_path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.eq_ignore_ascii_case("project.json"))
    {
        return parse_project_json_target(target_path, cache_dir);
    }

    // 6. Tìm ảnh preview đồng hành trong thư mục workshop
    if let Some(companion_thumb) = find_companion_thumbnail(parent_dir) {
        return Ok(WeWallpaperInfo {
            title,
            wallpaper_type: "scene".to_string(),
            media_path: companion_thumb.clone(),
            is_video: false,
            thumbnail_path: Some(companion_thumb),
        });
    }

    // Mặc định fallback nếu không nhận diện được định dạng
    let thumb = find_companion_thumbnail(parent_dir);
    Ok(WeWallpaperInfo {
        title,
        wallpaper_type: "unknown".to_string(),
        media_path: target_path.to_string_lossy().to_string(),
        is_video: false,
        thumbnail_path: thumb,
    })
}

/// Bộ phân giải nhị phân (Binary Parser) cho file .pkg của Wallpaper Engine.
/// Trích xuất video hoặc ảnh texture HD 4K gốc theo thuật toán WESyncServer.js.
pub fn parse_pkg_wallpaper(
    pkg_path: &Path,
    parent_dir: &Path,
    cache_dir: &Path,
    title: Option<String>,
) -> Result<WeWallpaperInfo, String> {
    let file = File::open(pkg_path).map_err(|e| format!("Failed to open .pkg file: {e}"))?;
    let mut reader = BufReader::new(file);

    let (version, entries, data_start) = parse_pkg_header(&mut reader)?;
    let pkg_hash = hash_path(pkg_path);

    // 1. Kiểm tra xem bên trong package có file video (.mp4/.webm) không
    let video_entry = entries.iter().find(|e| {
        let lower = e.name.to_ascii_lowercase();
        lower.ends_with(".mp4") || lower.ends_with(".webm")
    });

    if let Some(entry) = video_entry {
        let safe_name = sanitize_pkg_filename(&entry.name);
        let out_path = cache_dir.join(format!("pkg_{pkg_hash}_{safe_name}"));
        if !out_path.is_file() {
            let _ = std::fs::create_dir_all(cache_dir);
            extract_pkg_entry(&mut reader, data_start, entry, &out_path)?;
        }
        let thumbnail_path = find_companion_thumbnail(parent_dir);
        return Ok(WeWallpaperInfo {
            title,
            wallpaper_type: "video".to_string(),
            media_path: out_path.to_string_lossy().to_string(),
            is_video: true,
            thumbnail_path,
        });
    }

    // 2. Trích xuất Texture HD/4K từ file .tex/.png/.jpg lớn nhất bên trong .pkg (WESyncServer.js logic)
    let largest_tex = entries
        .iter()
        .filter(|e| {
            let lower = e.name.to_ascii_lowercase();
            lower.ends_with(".tex")
                || lower.ends_with(".png")
                || lower.ends_with(".jpg")
                || lower.ends_with(".jpeg")
        })
        .max_by_key(|e| e.size);

    if let Some(entry) = largest_tex {
        if let Some(hd_path) = carve_embedded_image(&mut reader, data_start, entry, cache_dir, &pkg_hash) {
            let path_str = hd_path.to_string_lossy().to_string();
            return Ok(WeWallpaperInfo {
                title,
                wallpaper_type: "scene".to_string(),
                media_path: path_str.clone(),
                is_video: false,
                thumbnail_path: Some(path_str),
            });
        }
    }

    // 3. Nếu không trích xuất được HD từ .pkg, tìm ảnh preview đồng hành trong thư mục workshop
    if let Some(companion_thumb) = find_companion_thumbnail(parent_dir) {
        return Ok(WeWallpaperInfo {
            title,
            wallpaper_type: "scene".to_string(),
            media_path: companion_thumb.clone(),
            is_video: false,
            thumbnail_path: Some(companion_thumb),
        });
    }

    // 4. Fallback cuối cùng
    Ok(WeWallpaperInfo {
        title,
        wallpaper_type: format!("scene ({version})"),
        media_path: pkg_path.to_string_lossy().to_string(),
        is_video: false,
        thumbnail_path: None,
    })
}

/// Đọc Header cấu trúc PKGV
pub fn parse_pkg_header<R: Read + Seek>(
    reader: &mut R,
) -> Result<(String, Vec<PkgEntry>, u64), String> {
    let mut buf4 = [0u8; 4];

    // 1. Độ dài chuỗi Version
    reader
        .read_exact(&mut buf4)
        .map_err(|e| format!("Failed to read version length: {e}"))?;
    let ver_len = u32::from_le_bytes(buf4) as usize;
    if ver_len == 0 || ver_len > 128 {
        return Err(format!("Invalid PKGV version length: {ver_len}"));
    }

    // 2. Chuỗi Version (e.g. PKGV0001, PKGV0019)
    let mut ver_buf = vec![0u8; ver_len];
    reader
        .read_exact(&mut ver_buf)
        .map_err(|e| format!("Failed to read version string: {e}"))?;
    let version = String::from_utf8_lossy(&ver_buf).to_string();
    if !version.starts_with("PKGV") {
        return Err(format!("Not a valid PKGV archive header: {version}"));
    }

    // 3. Số lượng tệp con
    reader
        .read_exact(&mut buf4)
        .map_err(|e| format!("Failed to read file count: {e}"))?;
    let file_count = u32::from_le_bytes(buf4) as usize;
    if file_count > 50_000 {
        return Err(format!("Excessive file count in PKGV: {file_count}"));
    }

    // 4. Đọc bảng mục lục tệp (tránh pre-alloc mù 50k slot trên file hỏng)
    let mut entries = Vec::with_capacity(file_count.min(1024));
    for _ in 0..file_count {
        reader
            .read_exact(&mut buf4)
            .map_err(|e| format!("Failed to read entry name length: {e}"))?;
        let name_len = u32::from_le_bytes(buf4) as usize;
        if name_len > 1024 {
            return Err("PKGV entry name too long".to_string());
        }

        let mut name_buf = vec![0u8; name_len];
        reader
            .read_exact(&mut name_buf)
            .map_err(|e| format!("Failed to read entry name: {e}"))?;
        let name = String::from_utf8_lossy(&name_buf).to_string();

        reader
            .read_exact(&mut buf4)
            .map_err(|e| format!("Failed to read entry offset: {e}"))?;
        let offset = u32::from_le_bytes(buf4);

        reader
            .read_exact(&mut buf4)
            .map_err(|e| format!("Failed to read entry size: {e}"))?;
        let size = u32::from_le_bytes(buf4);

        entries.push(PkgEntry { name, offset, size });
    }

    let data_start = reader
        .stream_position()
        .map_err(|e| format!("Failed to get stream position: {e}"))?;

    Ok((version, entries, data_start))
}

/// Trích xuất một file con từ PKGV ra đĩa
pub fn extract_pkg_entry<R: Read + Seek>(
    reader: &mut R,
    data_start: u64,
    entry: &PkgEntry,
    out_path: &Path,
) -> Result<(), String> {
    if entry.size as u64 > MAX_PKG_VIDEO_BYTES {
        return Err(format!(
            "PKGV entry exceeds maximum extraction size ({} bytes)",
            entry.size
        ));
    }
    let start_pos = data_start
        .checked_add(entry.offset as u64)
        .ok_or_else(|| "PKGV entry offset overflow".to_string())?;
    reader
        .seek(SeekFrom::Start(start_pos))
        .map_err(|e| format!("Failed to seek to entry data: {e}"))?;

    use std::sync::atomic::{AtomicU64, Ordering};
    static PKG_SEQ: AtomicU64 = AtomicU64::new(0);
    let seq = PKG_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_path = out_path.with_extension(format!("part.{}.{seq}", std::process::id()));
    let copy_res = (|| -> Result<(), String> {
        let mut out_file = File::create(&tmp_path)
            .map_err(|e| format!("Failed to create temp extracted file {}: {e}", tmp_path.display()))?;
        let mut take_reader = reader.take(entry.size as u64);
        let copied = std::io::copy(&mut take_reader, &mut out_file)
            .map_err(|e| format!("Failed to copy entry bytes: {e}"))?;
        if copied != entry.size as u64 {
            return Err(format!(
                "Truncated PKGV entry: expected {} bytes, read {copied}",
                entry.size
            ));
        }
        drop(out_file);
        replace_file_atomic(&tmp_path, out_path)
            .map_err(|e| format!("Failed to finalize extracted file {}: {e}", out_path.display()))
    })();

    if let Err(err) = copy_res {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(err);
    }

    Ok(())
}

/// Đọc tiêu đề wallpaper từ file `project.json` trong thư mục
fn read_project_title(dir: &Path) -> Option<String> {
    let p_json = dir.join("project.json");
    if !p_json.is_file() {
        return None;
    }
    let content = std::fs::read_to_string(p_json).ok()?;
    let parsed: serde_json::Value = serde_json::from_str(&content).ok()?;
    parsed
        .get("title")
        .and_then(|t| t.as_str())
        .map(|s| s.to_string())
}

/// Tìm file ảnh thumbnail/preview trong thư mục của wallpaper
fn find_companion_thumbnail(dir: &Path) -> Option<String> {
    let candidates = [
        "preview.jpg",
        "preview.png",
        "preview.jpeg",
        "preview.gif",
        "preview.webp",
    ];

    for name in &candidates {
        let p = dir.join(name);
        if p.is_file() {
            return Some(p.to_string_lossy().to_string());
        }
    }

    // Nếu có `project.json` chỉ định thuộc tính "preview"
    let p_json = dir.join("project.json");
    if p_json.is_file() {
        if let Ok(content) = std::fs::read_to_string(&p_json) {
            if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&content) {
                if let Some(prev) = parsed.get("preview").and_then(|p| p.as_str()) {
                    if let Some(custom_p) = resolve_contained_path(dir, prev) {
                        return Some(custom_p.to_string_lossy().to_string());
                    }
                }
            }
        }
    }

    None
}

/// Xử lý trường hợp trỏ trực tiếp vào `project.json`
fn parse_project_json_target(
    project_json_path: &Path,
    cache_dir: &Path,
) -> Result<WeWallpaperInfo, String> {
    let parent_dir = project_json_path.parent().unwrap_or(project_json_path);
    let content = std::fs::read_to_string(project_json_path)
        .map_err(|e| format!("Failed to read project.json: {e}"))?;
    let parsed: serde_json::Value = serde_json::from_str(&content)
        .map_err(|e| format!("Failed to parse project.json: {e}"))?;

    let title = parsed
        .get("title")
        .and_then(|t| t.as_str())
        .map(|s| s.to_string());

    if let Some(file_rel) = parsed.get("file").and_then(|f| f.as_str()) {
        if let Some(target) = resolve_contained_path(parent_dir, file_rel) {
            return resolve_wallpaper_target_inner(&target, cache_dir, false);
        }
    }

    let thumb = find_companion_thumbnail(parent_dir);
    Ok(WeWallpaperInfo {
        title,
        wallpaper_type: "scene".to_string(),
        media_path: thumb.clone().unwrap_or_default(),
        is_video: false,
        thumbnail_path: thumb,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_we_dir(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("binbox_we_test_{name}_{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn extract_wallpaper_skips_question_keys_and_picks_selected() {
        let json = serde_json::json!({
            "?config": { "general": {} },
            "Shadow": {
                "general": {
                    "wallpaperconfig": {
                        "selectedwallpapers": {
                            "Monitor1": {
                                "file": "D:/Wallpapers/demo/project.json"
                            }
                        }
                    }
                }
            }
        });
        assert_eq!(
            extract_wallpaper_file_from_json(&json).as_deref(),
            Some("D:/Wallpapers/demo/project.json")
        );
    }

    #[test]
    fn read_title_and_companion_thumbnail_work() {
        let dir = temp_we_dir("thumb");
        let custom_thumb = dir.join("custom_preview.png");
        fs::write(&custom_thumb, b"png").unwrap();
        fs::write(
            dir.join("project.json"),
            r#"{"title":"Neon Horizon","preview":"custom_preview.png"}"#,
        )
        .unwrap();

        assert_eq!(read_project_title(&dir).as_deref(), Some("Neon Horizon"));
        let thumb = find_companion_thumbnail(&dir).unwrap();
        assert!(thumb.ends_with("custom_preview.png"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn parse_project_json_falls_back_to_scene_with_thumbnail() {
        let dir = temp_we_dir("scene");
        let cache = dir.join("cache");
        fs::create_dir_all(&cache).unwrap();
        fs::write(dir.join("preview.jpg"), b"jpg").unwrap();
        let proj = dir.join("project.json");
        fs::write(&proj, r#"{"title":"Scene Demo","file":"scene.pkg"}"#).unwrap();

        let info = parse_project_json_target(&proj, &cache).unwrap();
        assert_eq!(info.title.as_deref(), Some("Scene Demo"));
        assert_eq!(info.wallpaper_type, "scene");
        assert!(!info.is_video);
        assert!(info.thumbnail_path.as_deref().unwrap_or("").ends_with("preview.jpg"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn parse_project_json_blocks_self_recursion_and_path_traversal() {
        let dir = temp_we_dir("traversal");
        let wp_dir = dir.join("workshop_item");
        let cache = dir.join("cache");
        fs::create_dir_all(&wp_dir).unwrap();
        fs::create_dir_all(&cache).unwrap();

        // File sitting outside the wallpaper directory that traversal tries to reach
        let outside_img = dir.join("secret.png");
        fs::write(&outside_img, b"png-outside").unwrap();

        // Case 1: Self-referencing project.json must not recurse infinitely
        let self_proj = wp_dir.join("project.json");
        fs::write(&self_proj, r#"{"title":"Loop","file":"project.json"}"#).unwrap();
        let loop_info = resolve_wallpaper_target(&self_proj, &cache).unwrap();
        assert_eq!(loop_info.title.as_deref(), Some("Loop"));

        // Case 2: Traversal in both `file` and `preview` must be rejected
        fs::write(
            &self_proj,
            r#"{"title":"Escape","file":"../secret.png","preview":"../secret.png"}"#,
        )
        .unwrap();
        let esc_info = resolve_wallpaper_target(&self_proj, &cache).unwrap();
        assert!(
            !esc_info.media_path.contains("secret.png"),
            "traversal target leaked into media_path: {}",
            esc_info.media_path
        );
        assert!(
            esc_info.thumbnail_path.is_none(),
            "traversal preview leaked: {:?}",
            esc_info.thumbnail_path
        );

        // Case 3: Absolute & UNC paths in `preview` / `file` must be rejected
        assert!(resolve_contained_path(&wp_dir, &outside_img.to_string_lossy()).is_none());
        assert!(resolve_contained_path(&wp_dir, r"\\attacker\share\preview.png").is_none());

        // Case 4: PKGV filename sanitization neutralizes traversal & colons
        assert_eq!(sanitize_pkg_filename("../../evil:video.mp4"), "evil_video.mp4");

        let _ = fs::remove_dir_all(&dir);
    }
}
