//! Hành vi cửa sổ kiểu Windows cho một cửa sổ `decorations: false`.
//!
//! Chuột phải lên titlebar không ra menu hệ thống. Titlebar tự vẽ thì vùng đó là
//!    client area, Windows không sinh `WM_NCRBUTTONUP`, nên menu Restore/Move/Size/Close
//!    biến mất. Tự gọi `TrackPopupMenu` trên `GetSystemMenu` là dựng lại đúng menu gốc,
//!    đúng ngôn ngữ hệ thống.
//!
//! Fullscreen phải đi qua API Tauri/Tao: trên Windows nó không chỉ đổi rect/style mà còn
//! gọi `ITaskbarList2::MarkFullscreenWindow`, là tín hiệu chính thức để Shell hạ taskbar.

#[cfg(target_os = "windows")]
mod win {
    use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        EnableMenuItem, GetCursorPos, GetSystemMenu, IsZoomed, PostMessageW, SetForegroundWindow,
        SetWindowPos, TrackPopupMenu, MF_DISABLED, MF_ENABLED, MF_GRAYED, SC_CLOSE, SC_MAXIMIZE,
        SC_MINIMIZE, SC_MOVE, SC_RESTORE, SC_SIZE, SWP_NOACTIVATE, SWP_NOZORDER, TPM_LEFTALIGN,
        TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_SYSCOMMAND,
    };

    /// Lấy `HWND` mà không phụ thuộc Tauri đang link bản `windows` nào: đi vòng qua `isize`
    /// nên cả kiểu con trỏ (0.5x trở lên) lẫn kiểu số (bản cũ) đều ra cùng một giá trị.
    pub fn hwnd_of(window: &tauri::Window) -> Result<HWND, String> {
        let raw = window.hwnd().map_err(|e| e.to_string())?;
        Ok(HWND(raw.0 as _))
    }

    /// Kéo cửa sổ phủ trọn màn hình vật lý đang chứa nó.
    ///
    /// Cần cái này vì `rcMonitor` (cả màn hình) khác `rcWork` (đã trừ taskbar), và với một
    /// cửa sổ không viền thì Windows rất hay chọn `rcWork` giùm ta. Gọi sau khi Tao đã đổi
    /// style xong: đây là lời cuối cùng về hình chữ nhật, không phải lời đầu tiên.
    pub fn cover_monitor(hwnd: HWND) {
        unsafe {
            let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if !GetMonitorInfoW(monitor, &mut info).as_bool() {
                return;
            }
            let r = info.rcMonitor;
            let _ = SetWindowPos(
                hwnd,
                None,
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }

    pub fn system_menu(hwnd: HWND) {
        unsafe {
            let menu = GetSystemMenu(hwnd, false);
            if menu.is_invalid() {
                return;
            }
            let maximized = IsZoomed(hwnd).as_bool();
            let set = |item: u32, on: bool| {
                let _ = EnableMenuItem(
                    menu,
                    item,
                    if on { MF_ENABLED } else { MF_GRAYED | MF_DISABLED },
                );
            };
            set(SC_RESTORE, maximized);
            set(SC_MOVE, !maximized);
            set(SC_SIZE, !maximized);
            set(SC_MINIMIZE, true);
            set(SC_MAXIMIZE, !maximized);
            set(SC_CLOSE, true);

            let mut point = POINT::default();
            if GetCursorPos(&mut point).is_err() {
                return;
            }
            // Menu bật lên bám theo foreground window; không kéo cửa sổ lên trước thì nó
            // đóng ngay ở click kế tiếp mà không kịp trả về lệnh nào.
            let _ = SetForegroundWindow(hwnd);
            let picked = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_LEFTALIGN,
                point.x,
                point.y,
                Some(0),
                hwnd,
                None,
            );
            if picked.0 != 0 {
                let _ = PostMessageW(
                    Some(hwnd),
                    WM_SYSCOMMAND,
                    WPARAM(picked.0 as usize),
                    LPARAM(0),
                );
            }
        }
    }
}

#[tauri::command]
pub fn app_window_minimize(window: tauri::Window) {
    let _ = window.minimize();
}

#[tauri::command]
pub fn app_window_toggle_maximize(window: tauri::Window) -> Result<bool, String> {
    let is_max = window.is_maximized().unwrap_or(false);
    if is_max {
        window.unmaximize().map_err(|e| e.to_string())?;
    } else {
        window.maximize().map_err(|e| e.to_string())?;
    }
    Ok(!is_max)
}

#[tauri::command]
pub fn app_window_is_maximized(window: tauri::Window) -> bool {
    window.is_maximized().unwrap_or(false)
}

#[tauri::command]
pub fn app_window_close(window: tauri::Window) {
    let _ = window.close();
}

/// Chuột phải lên vùng titlebar tự vẽ → menu hệ thống thật của Windows.
#[tauri::command]
pub fn app_window_system_menu(window: tauri::Window) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        let hwnd = win::hwnd_of(&window)?;
        win::system_menu(hwnd);
    }
    #[cfg(not(target_os = "windows"))]
    let _ = window;
    Ok(())
}

/// Mở Emoji Picker nguyên bản của Windows (Win + Period).
#[tauri::command]
pub fn app_open_emoji_picker() -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        use windows::Win32::UI::Input::KeyboardAndMouse::{
            keybd_event, KEYEVENTF_KEYUP, VK_LWIN, VK_OEM_PERIOD,
        };
        unsafe {
            keybd_event(VK_LWIN.0 as u8, 0, Default::default(), 0);
            keybd_event(VK_OEM_PERIOD.0 as u8, 0, Default::default(), 0);
            keybd_event(VK_OEM_PERIOD.0 as u8, 0, KEYEVENTF_KEYUP, 0);
            keybd_event(VK_LWIN.0 as u8, 0, KEYEVENTF_KEYUP, 0);
        }
    }
    Ok(())
}

#[cfg(target_os = "windows")]
struct ClipboardGuard;

#[cfg(target_os = "windows")]
impl ClipboardGuard {
    fn open() -> Result<Self, String> {
        extern "system" {
            fn OpenClipboard(hWndNewOwner: *mut std::ffi::c_void) -> i32;
        }
        // Another app (e.g. Windows Clipboard History) can briefly hold the clipboard lock.
        for attempt in 0..6 {
            if unsafe { OpenClipboard(std::ptr::null_mut()) } != 0 {
                return Ok(Self);
            }
            if attempt < 5 {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        }
        Err("Cannot open Windows clipboard".into())
    }
}

#[cfg(target_os = "windows")]
impl Drop for ClipboardGuard {
    fn drop(&mut self) {
        extern "system" {
            fn CloseClipboard() -> i32;
        }
        unsafe {
            let _ = CloseClipboard();
        }
    }
}

const MAX_CLIPBOARD_PIXELS: usize = 64_000_000; // ~256 MB RGBA cap
const MAX_CLIPBOARD_TEXT_UTF16_UNITS: usize = 8 * 1024 * 1024; // 16 MB UTF-16 cap
const MAX_DROPPED_IMAGE_BYTES: u64 = 50 * 1024 * 1024; // 50 MB
const ALLOWED_IMAGE_EXTS: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "webp", "bmp", "ico", "tif", "tiff", "avif",
];

#[cfg(target_os = "windows")]
fn system32_binary(exe_name: &str) -> std::path::PathBuf {
    let sys_root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_string());
    let full = std::path::PathBuf::from(sys_root)
        .join("System32")
        .join(exe_name);
    if full.is_file() {
        full
    } else {
        std::path::PathBuf::from(exe_name)
    }
}

/// Safely extracts NUL-terminated UTF-16LE file paths from a Windows `CF_HDROP` `DROPFILES`
/// byte buffer without creating unaligned `&[u16]` references.
pub fn parse_cf_hdrop_wide_paths(raw: &[u8]) -> Vec<String> {
    if raw.len() < 20 {
        return Vec::new();
    }
    let p_files = u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]) as usize;
    let f_wide = i32::from_le_bytes([raw[16], raw[17], raw[18], raw[19]]) != 0;
    if !f_wide || p_files >= raw.len() {
        return Vec::new();
    }
    let units: Vec<u16> = raw[p_files..]
        .chunks_exact(2)
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .collect();

    let mut paths = Vec::new();
    let mut start = 0usize;
    while start < units.len() {
        let len = units[start..]
            .iter()
            .position(|&u| u == 0)
            .unwrap_or(units.len() - start);
        if len == 0 {
            break;
        }
        paths.push(String::from_utf16_lossy(&units[start..start + len]));
        start += len + 1;
    }
    paths
}

fn checked_rgba_len(width: u32, height: u32) -> Result<usize, String> {
    if width == 0 || height == 0 {
        return Err("Invalid zero-dimension bitmap".into());
    }
    let pixels = (width as usize)
        .checked_mul(height as usize)
        .ok_or_else(|| "Bitmap dimensions overflow".to_string())?;
    if pixels > MAX_CLIPBOARD_PIXELS {
        return Err(format!("Clipboard image exceeds maximum size ({pixels} pixels)"));
    }
    pixels
        .checked_mul(4)
        .ok_or_else(|| "Bitmap buffer size overflow".to_string())
}

/// Đọc text từ Clipboard của Windows trực tiếp qua Win32 API (không bị chặn bởi browser sandbox).
#[tauri::command]
pub fn app_clipboard_read_text() -> Result<String, String> {
    #[cfg(target_os = "windows")]
    {
        extern "system" {
            fn GetClipboardData(uFormat: u32) -> *mut std::ffi::c_void;
            fn GlobalLock(hMem: *mut std::ffi::c_void) -> *mut std::ffi::c_void;
            fn GlobalUnlock(hMem: *mut std::ffi::c_void) -> i32;
            fn GlobalSize(hMem: *mut std::ffi::c_void) -> usize;
        }
        const CF_UNICODETEXT: u32 = 13;
        let Ok(_clip) = ClipboardGuard::open() else {
            return Ok(String::new());
        };
        unsafe {
            let h = GetClipboardData(CF_UNICODETEXT);
            let text = if !h.is_null() {
                let raw_units = GlobalSize(h) / std::mem::size_of::<u16>();
                let max_units = raw_units.min(MAX_CLIPBOARD_TEXT_UTF16_UNITS);
                let ptr = GlobalLock(h) as *const u16;
                if !ptr.is_null() && max_units > 0 {
                    let mut len = 0usize;
                    while len < max_units && *ptr.add(len) != 0 {
                        len += 1;
                    }
                    let slice = std::slice::from_raw_parts(ptr, len);
                    let s = String::from_utf16_lossy(slice);
                    let _ = GlobalUnlock(h);
                    s
                } else {
                    if !ptr.is_null() {
                        let _ = GlobalUnlock(h);
                    }
                    String::new()
                }
            } else {
                String::new()
            };
            Ok(text)
        }
    }
    #[cfg(not(target_os = "windows"))]
    Ok(String::new())
}

/// Ghi text vào Clipboard của Windows trực tiếp qua Win32 API.
#[tauri::command]
pub fn app_clipboard_write_text(text: String) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        extern "system" {
            fn EmptyClipboard() -> i32;
            fn SetClipboardData(uFormat: u32, hMem: *mut std::ffi::c_void) -> *mut std::ffi::c_void;
            fn GlobalAlloc(uFlags: u32, dwBytes: usize) -> *mut std::ffi::c_void;
            fn GlobalFree(hMem: *mut std::ffi::c_void) -> *mut std::ffi::c_void;
            fn GlobalLock(hMem: *mut std::ffi::c_void) -> *mut std::ffi::c_void;
            fn GlobalUnlock(hMem: *mut std::ffi::c_void) -> i32;
        }
        const CF_UNICODETEXT: u32 = 13;
        const GMEM_MOVEABLE: u32 = 0x0002;
        let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        let bytes = wide.len() * std::mem::size_of::<u16>();
        let _clip = ClipboardGuard::open()?;
        unsafe {
            let _ = EmptyClipboard();
            let h = GlobalAlloc(GMEM_MOVEABLE, bytes);
            if h.is_null() {
                return Err("GlobalAlloc failed for clipboard text".into());
            }
            let ptr = GlobalLock(h) as *mut u16;
            if !ptr.is_null() {
                std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
                let _ = GlobalUnlock(h);
                if SetClipboardData(CF_UNICODETEXT, h).is_null() {
                    let _ = GlobalFree(h);
                    return Err("SetClipboardData failed".into());
                }
            } else {
                let _ = GlobalFree(h);
                return Err("GlobalLock failed for clipboard text".into());
            }
        }
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn png_clipboard_format() -> u32 {
    extern "system" {
        fn RegisterClipboardFormatW(lpszFormat: *const u16) -> u32;
    }
    static PNG_NAME: [u16; 4] = [b'P' as u16, b'N' as u16, b'G' as u16, 0];
    unsafe { RegisterClipboardFormatW(PNG_NAME.as_ptr()) }
}

fn next_temp_paste_path(ext: &str) -> std::path::PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let clean_ext = ext.trim_start_matches('.');
    let final_ext = if clean_ext.is_empty() { "png" } else { clean_ext };
    std::env::temp_dir().join(format!("binbox-paste-{ts}-{seq}.{final_ext}"))
}

pub fn encode_rgba_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    use image::ImageEncoder;
    let expected_len = checked_rgba_len(width, height)?;
    if rgba.len() != expected_len {
        return Err("Invalid RGBA buffer dimensions".into());
    }
    let mut out = Vec::new();
    let encoder = image::codecs::png::PngEncoder::new(&mut out);
    encoder
        .write_image(rgba, width, height, image::ExtendedColorType::Rgba8)
        .map_err(|e| format!("Failed to encode clipboard PNG: {e}"))?;
    Ok(out)
}

/// Kiểm tra nhanh OS Clipboard hiện có chứa dữ liệu ảnh (PNG / DIB / Bitmap) hay không.
#[tauri::command]
pub fn app_clipboard_has_image() -> Result<bool, String> {
    #[cfg(target_os = "windows")]
    {
        extern "system" {
            fn IsClipboardFormatAvailable(format: u32) -> i32;
        }
        const CF_BITMAP: u32 = 2;
        const CF_DIB: u32 = 8;
        const CF_DIBV5: u32 = 17;
        let cf_png = png_clipboard_format();
        unsafe {
            let has_img = IsClipboardFormatAvailable(CF_DIB) != 0
                || IsClipboardFormatAvailable(CF_DIBV5) != 0
                || IsClipboardFormatAvailable(CF_BITMAP) != 0
                || (cf_png != 0 && IsClipboardFormatAvailable(cf_png) != 0);
            Ok(has_img)
        }
    }
    #[cfg(not(target_os = "windows"))]
    Ok(false)
}

/// Lưu ảnh từ Windows Clipboard ra `%TEMP%\binbox-paste-<timestamp>.png` và trả về đường dẫn.
#[tauri::command]
pub fn app_clipboard_save_image_temp() -> Result<String, String> {
    #[cfg(target_os = "windows")]
    {
        use windows::Win32::Graphics::Gdi::{
            CreateCompatibleDC, DeleteDC, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP,
            BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP, HGDIOBJ,
        };
        extern "system" {
            fn IsClipboardFormatAvailable(format: u32) -> i32;
            fn GetClipboardData(uFormat: u32) -> *mut std::ffi::c_void;
            fn GlobalLock(hMem: *mut std::ffi::c_void) -> *mut std::ffi::c_void;
            fn GlobalUnlock(hMem: *mut std::ffi::c_void) -> i32;
            fn GlobalSize(hMem: *mut std::ffi::c_void) -> usize;
        }
        const CF_BITMAP: u32 = 2;
        let cf_png = png_clipboard_format();
        let clip = ClipboardGuard::open()?;

        unsafe {
            // 1. Ưu tiên định dạng PNG gốc nếu clipboard có sẵn.
            if cf_png != 0 && IsClipboardFormatAvailable(cf_png) != 0 {
                let h = GetClipboardData(cf_png);
                if !h.is_null() {
                    let size = GlobalSize(h);
                    if size as u64 > MAX_DROPPED_IMAGE_BYTES {
                        return Err(format!(
                            "Clipboard PNG exceeds maximum allowed size ({} MB)",
                            MAX_DROPPED_IMAGE_BYTES / (1024 * 1024)
                        ));
                    }
                    let ptr = GlobalLock(h) as *const u8;
                    if !ptr.is_null() && size > 0 {
                        let bytes = std::slice::from_raw_parts(ptr, size).to_vec();
                        let _ = GlobalUnlock(h);
                        drop(clip);
                        let dest = next_temp_paste_path("png");
                        std::fs::write(&dest, &bytes).map_err(|e| e.to_string())?;
                        return Ok(dest.to_string_lossy().into_owned());
                    }
                    if !ptr.is_null() {
                        let _ = GlobalUnlock(h);
                    }
                }
            }

            // 2. Fallback sang CF_BITMAP (Windows tự chuyển CF_DIB / CF_DIBV5 sang CF_BITMAP).
            if IsClipboardFormatAvailable(CF_BITMAP) != 0 {
                let h = GetClipboardData(CF_BITMAP);
                if !h.is_null() {
                    let hbmp = HBITMAP(h);
                    let mut bmp = BITMAP::default();
                    let obj_res = GetObjectW(
                        HGDIOBJ(hbmp.0),
                        std::mem::size_of::<BITMAP>() as i32,
                        Some(&mut bmp as *mut BITMAP as *mut std::ffi::c_void),
                    );
                    if obj_res > 0 && bmp.bmWidth > 0 && bmp.bmHeight > 0 {
                        let width = bmp.bmWidth as u32;
                        let height = bmp.bmHeight as u32;
                        let buf_len = checked_rgba_len(width, height)?;
                        let mut bmi = BITMAPINFO {
                            bmiHeader: BITMAPINFOHEADER {
                                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                                biWidth: width as i32,
                                biHeight: -(height as i32), // top-down
                                biPlanes: 1,
                                biBitCount: 32,
                                biCompression: BI_RGB.0,
                                ..Default::default()
                            },
                            ..Default::default()
                        };
                        let mut bgra = vec![0u8; buf_len];
                        let screen_dc = GetDC(None);
                        if screen_dc.is_invalid() {
                            return Err("Failed to acquire screen DC for clipboard bitmap".into());
                        }
                        let mem_dc = CreateCompatibleDC(Some(screen_dc));
                        if mem_dc.is_invalid() {
                            let _ = ReleaseDC(None, screen_dc);
                            return Err("Failed to create compatible DC for clipboard bitmap".into());
                        }
                        let lines = GetDIBits(
                            mem_dc,
                            hbmp,
                            0,
                            height,
                            Some(bgra.as_mut_ptr() as *mut std::ffi::c_void),
                            &mut bmi,
                            DIB_RGB_COLORS,
                        );
                        let _ = DeleteDC(mem_dc);
                        let _ = ReleaseDC(None, screen_dc);
                        drop(clip);

                        if lines > 0 {
                            let all_zero_alpha = bgra.chunks_exact(4).all(|px| px[3] == 0);
                            for px in bgra.chunks_exact_mut(4) {
                                px.swap(0, 2); // BGRA -> RGBA
                                if all_zero_alpha {
                                    px[3] = 255;
                                }
                            }
                            let png = encode_rgba_png(width, height, &bgra)?;
                            let dest = next_temp_paste_path("png");
                            std::fs::write(&dest, &png).map_err(|e| e.to_string())?;
                            return Ok(dest.to_string_lossy().into_owned());
                        }
                        return Err("Failed to extract bitmap pixels from clipboard".into());
                    }
                }
            }
        }
        Err("No image found in Windows clipboard".into())
    }
    #[cfg(not(target_os = "windows"))]
    Err("Clipboard image save is only supported on Windows".into())
}

#[cfg(target_os = "windows")]
fn is_image_ext(path: &std::path::Path) -> bool {
    matches!(
        path.extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .as_deref(),
        Some("png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp")
    )
}

/// Đọc ảnh từ Windows Clipboard (hỗ trợ PNG, CF_HDROP file ảnh, và CF_BITMAP/DIB).
#[cfg(target_os = "windows")]
fn read_clipboard_dynamic_image() -> Result<Option<image::DynamicImage>, String> {
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, DeleteDC, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP,
        BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP, HGDIOBJ,
    };
    extern "system" {
        fn IsClipboardFormatAvailable(format: u32) -> i32;
        fn GetClipboardData(uFormat: u32) -> *mut std::ffi::c_void;
        fn GlobalLock(hMem: *mut std::ffi::c_void) -> *mut std::ffi::c_void;
        fn GlobalUnlock(hMem: *mut std::ffi::c_void) -> i32;
        fn GlobalSize(hMem: *mut std::ffi::c_void) -> usize;
    }
    const CF_BITMAP: u32 = 2;
    const CF_HDROP: u32 = 15;
    let cf_png = png_clipboard_format();
    let clip = ClipboardGuard::open()?;

    unsafe {
        // 1. Ưu tiên định dạng PNG gốc nếu clipboard có sẵn.
        if cf_png != 0 && IsClipboardFormatAvailable(cf_png) != 0 {
            let h = GetClipboardData(cf_png);
            if !h.is_null() {
                let size = GlobalSize(h);
                if size as u64 > MAX_DROPPED_IMAGE_BYTES {
                    return Err(format!(
                        "Clipboard PNG exceeds maximum allowed size ({} MB)",
                        MAX_DROPPED_IMAGE_BYTES / (1024 * 1024)
                    ));
                }
                let ptr = GlobalLock(h) as *const u8;
                if !ptr.is_null() && size > 0 {
                    let bytes = std::slice::from_raw_parts(ptr, size).to_vec();
                    let _ = GlobalUnlock(h);
                    drop(clip);
                    let img = image::load_from_memory(&bytes).map_err(|e| e.to_string())?;
                    checked_rgba_len(img.width(), img.height())?;
                    return Ok(Some(img));
                }
                if !ptr.is_null() {
                    let _ = GlobalUnlock(h);
                }
            }
        }

        // 2. File ảnh được copy từ Windows Explorer (CF_HDROP).
        if IsClipboardFormatAvailable(CF_HDROP) != 0 {
            let h = GetClipboardData(CF_HDROP);
            if !h.is_null() {
                let size = GlobalSize(h).min(1024 * 1024);
                let ptr = GlobalLock(h) as *const u8;
                let mut first_image: Option<std::path::PathBuf> = None;
                if !ptr.is_null() && size >= 20 {
                    let raw = std::slice::from_raw_parts(ptr, size);
                    for path_str in parse_cf_hdrop_wide_paths(raw) {
                        if crate::fs_cmd::validate_reveal_target(&path_str).is_err() {
                            continue;
                        }
                        let candidate = std::path::PathBuf::from(&path_str);
                        if candidate.is_file() && is_image_ext(&candidate) {
                            let ok_size = std::fs::metadata(&candidate)
                                .map(|m| m.len() <= MAX_DROPPED_IMAGE_BYTES)
                                .unwrap_or(false);
                            if ok_size {
                                first_image = Some(candidate);
                                break;
                            }
                        }
                    }
                }
                if !ptr.is_null() {
                    let _ = GlobalUnlock(h);
                }
                if let Some(img_path) = first_image {
                    drop(clip);
                    let img = image::open(&img_path).map_err(|e| e.to_string())?;
                    checked_rgba_len(img.width(), img.height())?;
                    return Ok(Some(img));
                }
            }
        }

        // 3. Fallback sang CF_BITMAP (Windows tự chuyển CF_DIB / CF_DIBV5 sang CF_BITMAP).
        if IsClipboardFormatAvailable(CF_BITMAP) != 0 {
            let h = GetClipboardData(CF_BITMAP);
            if !h.is_null() {
                let hbmp = HBITMAP(h);
                let mut bmp = BITMAP::default();
                let obj_res = GetObjectW(
                    HGDIOBJ(hbmp.0),
                    std::mem::size_of::<BITMAP>() as i32,
                    Some(&mut bmp as *mut BITMAP as *mut std::ffi::c_void),
                );
                if obj_res > 0 && bmp.bmWidth > 0 && bmp.bmHeight > 0 {
                    let width = bmp.bmWidth as u32;
                    let height = bmp.bmHeight as u32;
                    let buf_len = checked_rgba_len(width, height)?;
                    let mut bmi = BITMAPINFO {
                        bmiHeader: BITMAPINFOHEADER {
                            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                            biWidth: width as i32,
                            biHeight: -(height as i32), // top-down
                            biPlanes: 1,
                            biBitCount: 32,
                            biCompression: BI_RGB.0,
                            ..Default::default()
                        },
                        ..Default::default()
                    };
                    let mut bgra = vec![0u8; buf_len];
                    let screen_dc = GetDC(None);
                    if screen_dc.is_invalid() {
                        return Err("Failed to acquire screen DC for clipboard bitmap".into());
                    }
                    let mem_dc = CreateCompatibleDC(Some(screen_dc));
                    if mem_dc.is_invalid() {
                        let _ = ReleaseDC(None, screen_dc);
                        return Err("Failed to create compatible DC for clipboard bitmap".into());
                    }
                    let lines = GetDIBits(
                        mem_dc,
                        hbmp,
                        0,
                        height,
                        Some(bgra.as_mut_ptr() as *mut std::ffi::c_void),
                        &mut bmi,
                        DIB_RGB_COLORS,
                    );
                    let _ = DeleteDC(mem_dc);
                    let _ = ReleaseDC(None, screen_dc);
                    drop(clip);

                    if lines > 0 {
                        let all_zero_alpha = bgra.chunks_exact(4).all(|px| px[3] == 0);
                        for px in bgra.chunks_exact_mut(4) {
                            px.swap(0, 2); // BGRA -> RGBA
                            if all_zero_alpha {
                                px[3] = 255;
                            }
                        }
                        let rgba = image::RgbaImage::from_raw(width, height, bgra)
                            .ok_or_else(|| "Invalid bitmap dimensions".to_string())?;
                        return Ok(Some(image::DynamicImage::ImageRgba8(rgba)));
                    }
                    return Err("Failed to extract bitmap pixels from clipboard".into());
                }
            }
        }
    }
    Ok(None)
}

/// Lưu ảnh từ Windows Clipboard theo chuẩn `agy-clipboard-paster`:
/// `%USERPROFILE%\clipboard_temp_<N>.jpg` (JPEG quality 80) và trả về số slot `N` để chèn `[#image-N] `.
#[tauri::command]
pub fn app_clipboard_save_agy_image() -> Result<Option<u32>, String> {
    #[cfg(target_os = "windows")]
    {
        let Some(img) = read_clipboard_dynamic_image()? else {
            return Ok(None);
        };
        let home = std::env::var_os("USERPROFILE")
            .map(std::path::PathBuf::from)
            .ok_or_else(|| "USERPROFILE environment variable not found".to_string())?;

        let rgb = img.to_rgb8();
        let mut slot = 1u32;
        while slot <= 99 {
            let jpg_path = home.join(format!("clipboard_temp_{slot}.jpg"));
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&jpg_path)
            {
                Ok(mut file) => {
                    let mut encoder =
                        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut file, 80);
                    if let Err(err) = encoder.encode(
                        rgb.as_raw(),
                        rgb.width(),
                        rgb.height(),
                        image::ExtendedColorType::Rgb8,
                    ) {
                        drop(file);
                        let _ = std::fs::remove_file(&jpg_path);
                        return Err(err.to_string());
                    }
                    return Ok(Some(slot));
                }
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                    slot += 1;
                }
                Err(err) => return Err(err.to_string()),
            }
        }
        Err("Too many clipboard_temp_*.jpg files in home directory".into())
    }
    #[cfg(not(target_os = "windows"))]
    Ok(None)
}

/// Validate that an auto-update download targets only official BinBox GitHub releases
/// and writes a safe `.exe`/`.msi` installer filename (no traversal, no arbitrary repos).
pub fn validate_update_download(
    download_url: &str,
    asset_name: &str,
) -> Result<(String, String), String> {
    let parsed = tauri::Url::parse(download_url.trim())
        .map_err(|_| "Invalid update download URL".to_string())?;
    if parsed.scheme() != "https"
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.port().is_some()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
    {
        return Err("Update download URL must be a plain HTTPS URL".to_string());
    }
    let host = parsed
        .host_str()
        .map(|h| h.to_ascii_lowercase())
        .unwrap_or_default();
    if host != "github.com" {
        return Err(format!("Blocked untrusted update host: {host}"));
    }
    let path_lower = parsed.path().to_ascii_lowercase();
    const EXPECTED_PREFIX: &str = "/harilowji/binbox/releases/download/";
    if !path_lower.starts_with(EXPECTED_PREFIX) || path_lower.len() <= EXPECTED_PREFIX.len() {
        return Err("Update URL must point to an official BinBox GitHub release asset".to_string());
    }
    if parsed
        .path_segments()
        .is_none_or(|mut segs| segs.any(|s| s.is_empty() || s == "." || s == ".."))
    {
        return Err("Update URL contains invalid path segments".to_string());
    }

    let trimmed_name = asset_name.trim();
    if trimmed_name.is_empty()
        || trimmed_name.len() > 128
        || trimmed_name.contains("..")
        || trimmed_name.contains('/')
        || trimmed_name.contains('\\')
        || !trimmed_name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
    {
        return Err("Invalid installer file name".to_string());
    }
    let lower_name = trimmed_name.to_ascii_lowercase();
    if !(lower_name.ends_with(".exe") || lower_name.ends_with(".msi")) {
        return Err("Update asset must be a .exe or .msi installer".to_string());
    }

    let normalized_url = parsed.to_string();
    if normalized_url
        .chars()
        .any(|c| c.is_control() || matches!(c, '"' | '&' | '|' | '<' | '>' | '^' | '!'))
    {
        return Err("Update URL contains unsafe characters".to_string());
    }

    Ok((normalized_url, trimmed_name.to_string()))
}

pub const MAX_UPDATER_LOG_BYTES: u64 = 512 * 1024;
const UPDATER_LOG_KEEP_BYTES: usize = 128 * 1024;
const MIN_INSTALLER_BYTES: u64 = 500_000;
const MAX_UPDATER_LOG_LINE_CHARS: usize = 4096;

/// Formats a Unix timestamp in seconds as an ISO-8601 UTC timestamp (`YYYY-MM-DDTHH:MM:SSZ`)
/// without pulling in external date crates.
fn format_utc_timestamp(unix_secs: u64) -> String {
    let secs_of_day = unix_secs % 86_400;
    let hour = secs_of_day / 3_600;
    let minute = (secs_of_day % 3_600) / 60;
    let second = secs_of_day % 60;

    // Howard Hinnant's civil-from-days algorithm (days since 1970-01-01).
    let z = (unix_secs / 86_400) as i64 + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let mut year = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    if month <= 2 {
        year += 1;
    }
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// Appends a single timestamped line to a bounded persistent `updater.log`, rotating
/// oversized logs while preserving the newest tail.
pub fn append_updater_log(log_path: &std::path::Path, message: &str) {
    use std::io::Write;
    if let Some(parent) = log_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let clean: String = message
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(MAX_UPDATER_LOG_LINE_CHARS)
        .collect();
    let unix_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let ts = format_utc_timestamp(unix_secs);
    let entry = format!("[{ts}] [rust] {clean}\r\n");

    let cur_len = std::fs::metadata(log_path).map(|m| m.len()).unwrap_or(0);
    if cur_len.saturating_add(entry.len() as u64) > MAX_UPDATER_LOG_BYTES {
        let mut rotated = Vec::new();
        rotated.extend_from_slice(format!("[{ts}] [rust] [LOG_ROTATED]\r\n").as_bytes());
        if let Ok(existing) = std::fs::read(log_path) {
            let max_tail = UPDATER_LOG_KEEP_BYTES.min(
                (MAX_UPDATER_LOG_BYTES as usize)
                    .saturating_sub(rotated.len() + entry.len() + 64),
            );
            if existing.len() > max_tail && max_tail > 0 {
                let slice = &existing[existing.len() - max_tail..];
                let aligned = slice
                    .iter()
                    .position(|&b| b == b'\n')
                    .map(|idx| &slice[idx + 1..])
                    .unwrap_or(slice);
                rotated.extend_from_slice(aligned);
            } else if max_tail > 0 {
                rotated.extend_from_slice(&existing);
            }
        }
        rotated.extend_from_slice(entry.as_bytes());
        let _ = std::fs::write(log_path, &rotated);
        return;
    }

    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path)
    {
        let _ = f.write_all(entry.as_bytes());
    }
}

fn resolve_updater_log_path(app: &tauri::AppHandle) -> std::path::PathBuf {
    use tauri::Manager;
    let dir = app
        .path()
        .app_log_dir()
        .or_else(|_| app.path().app_config_dir())
        .unwrap_or_else(|_| std::env::temp_dir());
    let _ = std::fs::create_dir_all(&dir);
    dir.join("updater.log")
}

/// Validates a downloaded Windows installer file on disk: checks minimum byte size and
/// verifies PE (`MZ` + `PE\0\0`) headers for `.exe` or OLE2 Compound File magic for `.msi`.
pub fn validate_downloaded_installer(
    path: &std::path::Path,
    asset_name: &str,
    min_bytes: u64,
) -> Result<u64, String> {
    use std::io::{Read, Seek, SeekFrom};

    let meta = std::fs::metadata(path).map_err(|e| format!("Cannot stat installer: {e}"))?;
    let size = meta.len();
    if size < min_bytes {
        return Err(format!(
            "Downloaded installer is unexpectedly small ({size} bytes < {min_bytes} bytes)"
        ));
    }

    let mut file =
        std::fs::File::open(path).map_err(|e| format!("Cannot open downloaded installer: {e}"))?;
    let lower = asset_name.trim().to_ascii_lowercase();

    if lower.ends_with(".exe") {
        if size < 64 {
            return Err("Downloaded .exe is too small for a PE DOS header".into());
        }
        let mut dos = [0u8; 64];
        file.read_exact(&mut dos)
            .map_err(|e| format!("Failed reading PE DOS header: {e}"))?;
        if &dos[0..2] != b"MZ" {
            return Err("Downloaded .exe failed PE magic check (missing MZ header)".into());
        }
        let pe_offset = u32::from_le_bytes([dos[60], dos[61], dos[62], dos[63]]) as u64;
        if pe_offset < 64 || pe_offset.saturating_add(4) > size {
            return Err(format!(
                "Downloaded .exe has invalid PE header offset ({pe_offset})"
            ));
        }
        file.seek(SeekFrom::Start(pe_offset))
            .map_err(|e| format!("Failed seeking to PE signature: {e}"))?;
        let mut pe_sig = [0u8; 4];
        file.read_exact(&mut pe_sig)
            .map_err(|e| format!("Failed reading PE signature: {e}"))?;
        if &pe_sig != b"PE\0\0" {
            return Err("Downloaded .exe failed PE signature check (missing PE\\0\\0)".into());
        }
        return Ok(size);
    }

    if lower.ends_with(".msi") {
        const OLE2_MAGIC: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
        let mut header = [0u8; 8];
        file.read_exact(&mut header)
            .map_err(|e| format!("Failed reading MSI header: {e}"))?;
        if header != OLE2_MAGIC {
            return Err("Downloaded .msi failed OLE2 magic check".into());
        }
        return Ok(size);
    }

    Err("Unsupported installer extension".into())
}

fn sanitize_batch_path(path: &str) -> Result<String, String> {
    if path.is_empty()
        || path.chars().any(|c| {
            c.is_control() || matches!(c, '"' | '&' | '|' | '<' | '>' | '^' | '!')
        })
    {
        return Err("Path contains characters unsafe for Windows batch execution".to_string());
    }
    Ok(path.replace('%', "%%"))
}

fn normalize_windows_path(path: &std::path::Path) -> Result<String, String> {
    let raw = path.to_string_lossy();
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Empty path".to_string());
    }
    if trimmed.starts_with(r"\\?\UNC\") || trimmed.starts_with(r"\\?\unc\") {
        return Err("UNC paths are not supported for update execution".to_string());
    }
    let stripped = trimmed.strip_prefix(r"\\?\").unwrap_or(trimmed);
    if stripped.starts_with(r"\\") || stripped.starts_with("//") {
        return Err("UNC paths are not supported for update execution".to_string());
    }
    // Strip trailing backslashes/slashes unless it is a drive root like `C:\`.
    let cleaned = if stripped.len() > 3 {
        stripped.trim_end_matches(['\\', '/'])
    } else {
        stripped
    };
    if cleaned.is_empty() {
        return Err("Invalid empty normalized path".to_string());
    }
    Ok(cleaned.to_string())
}

#[derive(Debug, Clone)]
pub struct ApplyUpdateScriptConfig {
    pub old_pid: u32,
    pub current_exe: std::path::PathBuf,
    pub installer_path: std::path::PathBuf,
    pub asset_name: String,
    pub log_path: std::path::PathBuf,
    pub target_url: String,
    pub downloaded_bytes: u64,
    pub relaunch: bool,
}

/// Generates a hardened Windows `apply_update.cmd` batch script that:
/// 1. Waits reliably for `old_pid` to exit via `tasklist.exe` + `PING.EXE` (never `timeout.exe`).
/// 2. Forces NSIS (`/S /D=<install_dir>`) or MSI (`INSTALLDIR="<install_dir>"`) to install into
///    the exact running application directory regardless of stale registry `InstallDirRegKey`.
/// 3. Syncs `app.exe` <-> `BinBox Studio.exe` aliases when the installer writes a different
///    canonical filename than the launched executable, rolling back cleanly on installer failure.
/// 4. Logs every phase, exit code, and relaunch target to `updater.log`.
pub fn build_apply_update_script(cfg: &ApplyUpdateScriptConfig) -> Result<String, String> {
    let clean_current_exe = normalize_windows_path(&cfg.current_exe)?;
    let current_exe_path = std::path::Path::new(&clean_current_exe);
    let current_exe_name = current_exe_path
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|n| !n.is_empty())
        .ok_or_else(|| "Failed to determine current executable filename".to_string())?;
    let install_dir_path = current_exe_path
        .parent()
        .ok_or_else(|| "Failed to determine installation directory".to_string())?;
    if install_dir_path.parent().is_none() {
        return Err("Refusing to run updater directly against a filesystem root".to_string());
    }

    let clean_install_dir = normalize_windows_path(install_dir_path)?;
    let clean_installer = normalize_windows_path(&cfg.installer_path)?;
    let clean_log_path = normalize_windows_path(&cfg.log_path)?;

    let exe_batch = sanitize_batch_path(&clean_current_exe)?;
    let exe_name_batch = sanitize_batch_path(current_exe_name)?;
    let install_dir_batch = sanitize_batch_path(&clean_install_dir)?;
    let inst_batch = sanitize_batch_path(&clean_installer)?;
    let log_batch = sanitize_batch_path(&clean_log_path)?;
    let url_batch = sanitize_batch_path(cfg.target_url.trim())?;

    let is_msi = cfg.asset_name.trim().to_ascii_lowercase().ends_with(".msi");
    let (installer_kind, install_invocation, exit_check) = if is_msi {
        (
            "msi",
            r#"start /wait "" "%SystemRoot%\System32\msiexec.exe" /i "%INST%" INSTALLDIR="%INSTALL_DIR%" /passive /norestart"#,
            "if \"%INSTALL_EXIT%\"==\"0\" goto install_ok\r\n\
             if \"%INSTALL_EXIT%\"==\"3010\" goto install_ok\r\n\
             goto install_failed\r\n\
             :install_ok",
        )
    } else {
        // NSIS rule: `/D=` MUST be the final argument and MUST NOT be quoted even with spaces.
        (
            "nsis",
            r#"start /wait "" "%INST%" /S /D=%INSTALL_DIR%"#,
            "if not \"%INSTALL_EXIT%\"==\"0\" goto install_failed",
        )
    };

    let relaunch_block = if cfg.relaunch {
        "if not exist \"%RELAUNCH_EXE%\" goto missing_relaunch\r\n\
         >>\"%LOG_FILE%\" echo [%DATE% %TIME%] [cmd] relaunch_target=%RELAUNCH_EXE%\r\n\
         start \"\" /D \"%INSTALL_DIR%\" \"%RELAUNCH_EXE%\"\r\n\
         set \"LAUNCH_EXIT=%ERRORLEVEL%\"\r\n\
         >>\"%LOG_FILE%\" echo [%DATE% %TIME%] [cmd] relaunch_exit_code=%LAUNCH_EXIT%\r\n\
         exit /b 0\r\n\
         \r\n\
         :missing_relaunch\r\n\
         >>\"%LOG_FILE%\" echo [%DATE% %TIME%] [cmd] relaunch_error=target_missing path=%RELAUNCH_EXE%\r\n\
         exit /b 1\r\n"
    } else {
        ">>%LOG_FILE_Q% echo [%DATE% %TIME%] [cmd] relaunch_skipped=disabled relaunch_target=%RELAUNCH_EXE%\r\n\
         exit /b 0\r\n"
    };

    let relaunch_section = relaunch_block.replace("%LOG_FILE_Q%", "\"%LOG_FILE%\"");

    Ok(format!(
        "@echo off\r\n\
         setlocal DisableDelayedExpansion\r\n\
         set \"OLD_PID={old_pid}\"\r\n\
         set \"CURRENT_EXE={exe_batch}\"\r\n\
         set \"CURRENT_EXE_NAME={exe_name_batch}\"\r\n\
         set \"INSTALL_DIR={install_dir_batch}\"\r\n\
         set \"INST={inst_batch}\"\r\n\
         set \"LOG_FILE={log_batch}\"\r\n\
         set \"TARGET_URL={url_batch}\"\r\n\
         set \"DOWNLOADED_BYTES={downloaded_bytes}\"\r\n\
         set \"RELAUNCH_EXE=%CURRENT_EXE%\"\r\n\
         \r\n\
         >>\"%LOG_FILE%\" echo [%DATE% %TIME%] [cmd] start pid=%OLD_PID% current_exe=%CURRENT_EXE% install_dir=%INSTALL_DIR% installer=%INST% target_url=%TARGET_URL% downloaded_bytes=%DOWNLOADED_BYTES%\r\n\
         \r\n\
         set /a WAIT_SECS=0\r\n\
         :wait_pid\r\n\
         \"%SystemRoot%\\System32\\tasklist.exe\" /FI \"PID eq %OLD_PID%\" /NH /FO CSV 2>nul | \"%SystemRoot%\\System32\\findstr.exe\" /C:\",\\\"%OLD_PID%\\\",\" >nul 2>&1\r\n\
         if errorlevel 1 goto pid_exited\r\n\
         if %WAIT_SECS% GEQ 20 goto pid_force_kill\r\n\
         set /a WAIT_SECS+=1\r\n\
         \"%SystemRoot%\\System32\\PING.EXE\" -n 2 127.0.0.1 >nul 2>&1\r\n\
         goto wait_pid\r\n\
         \r\n\
         :pid_force_kill\r\n\
         >>\"%LOG_FILE%\" echo [%DATE% %TIME%] [cmd] pid_timeout pid=%OLD_PID% waited_secs=%WAIT_SECS% action=taskkill\r\n\
         \"%SystemRoot%\\System32\\taskkill.exe\" /PID %OLD_PID% /T /F >>\"%LOG_FILE%\" 2>&1\r\n\
         set \"KILL_EXIT=%ERRORLEVEL%\"\r\n\
         >>\"%LOG_FILE%\" echo [%DATE% %TIME%] [cmd] taskkill_exit=%KILL_EXIT%\r\n\
         \"%SystemRoot%\\System32\\PING.EXE\" -n 3 127.0.0.1 >nul 2>&1\r\n\
         goto after_pid_wait\r\n\
         \r\n\
         :pid_exited\r\n\
         >>\"%LOG_FILE%\" echo [%DATE% %TIME%] [cmd] pid_exited pid=%OLD_PID% waited_secs=%WAIT_SECS%\r\n\
         \"%SystemRoot%\\System32\\PING.EXE\" -n 2 127.0.0.1 >nul 2>&1\r\n\
         \r\n\
         :after_pid_wait\r\n\
         set \"HAD_APP_ALIAS=0\"\r\n\
         set \"HAD_BRAND_ALIAS=0\"\r\n\
         if /i \"%CURRENT_EXE_NAME%\"==\"app.exe\" goto skip_stash_app\r\n\
         if not exist \"%INSTALL_DIR%\\app.exe\" goto skip_stash_app\r\n\
         del /f /q \"%INSTALL_DIR%\\app.exe.pre_update\" >nul 2>&1\r\n\
         move /y \"%INSTALL_DIR%\\app.exe\" \"%INSTALL_DIR%\\app.exe.pre_update\" >nul 2>&1\r\n\
         if not errorlevel 1 set \"HAD_APP_ALIAS=1\"\r\n\
         :skip_stash_app\r\n\
         \r\n\
         if /i \"%CURRENT_EXE_NAME%\"==\"BinBox Studio.exe\" goto skip_stash_brand\r\n\
         if not exist \"%INSTALL_DIR%\\BinBox Studio.exe\" goto skip_stash_brand\r\n\
         del /f /q \"%INSTALL_DIR%\\BinBox Studio.exe.pre_update\" >nul 2>&1\r\n\
         move /y \"%INSTALL_DIR%\\BinBox Studio.exe\" \"%INSTALL_DIR%\\BinBox Studio.exe.pre_update\" >nul 2>&1\r\n\
         if not errorlevel 1 set \"HAD_BRAND_ALIAS=1\"\r\n\
         :skip_stash_brand\r\n\
         \r\n\
         >>\"%LOG_FILE%\" echo [%DATE% %TIME%] [cmd] running_installer kind={installer_kind} install_dir=%INSTALL_DIR%\r\n\
         {install_invocation}\r\n\
         set \"INSTALL_EXIT=%ERRORLEVEL%\"\r\n\
         >>\"%LOG_FILE%\" echo [%DATE% %TIME%] [cmd] installer_exit_code=%INSTALL_EXIT%\r\n\
         {exit_check}\r\n\
         \r\n\
         set \"NEW_BIN=\"\r\n\
         if /i not \"%CURRENT_EXE_NAME%\"==\"BinBox Studio.exe\" if exist \"%INSTALL_DIR%\\BinBox Studio.exe\" set \"NEW_BIN=%INSTALL_DIR%\\BinBox Studio.exe\"\r\n\
         if not defined NEW_BIN if /i not \"%CURRENT_EXE_NAME%\"==\"app.exe\" if exist \"%INSTALL_DIR%\\app.exe\" set \"NEW_BIN=%INSTALL_DIR%\\app.exe\"\r\n\
         if not defined NEW_BIN goto sync_siblings\r\n\
         \r\n\
         >>\"%LOG_FILE%\" echo [%DATE% %TIME%] [cmd] sync_detected installed_bin=%NEW_BIN% target_exe=%CURRENT_EXE%\r\n\
         set /a COPY_TRY=0\r\n\
         :copy_primary\r\n\
         set /a COPY_TRY+=1\r\n\
         copy /y \"%NEW_BIN%\" \"%CURRENT_EXE%\" >nul 2>&1\r\n\
         set \"COPY_EXIT=%ERRORLEVEL%\"\r\n\
         if \"%COPY_EXIT%\"==\"0\" goto copy_primary_ok\r\n\
         if %COPY_TRY% GEQ 5 goto copy_primary_failed\r\n\
         \"%SystemRoot%\\System32\\PING.EXE\" -n 2 127.0.0.1 >nul 2>&1\r\n\
         goto copy_primary\r\n\
         \r\n\
         :copy_primary_ok\r\n\
         >>\"%LOG_FILE%\" echo [%DATE% %TIME%] [cmd] sync_primary_ok attempts=%COPY_TRY% target=%CURRENT_EXE%\r\n\
         if \"%HAD_APP_ALIAS%\"==\"1\" if not exist \"%INSTALL_DIR%\\app.exe\" copy /y \"%NEW_BIN%\" \"%INSTALL_DIR%\\app.exe\" >nul 2>&1\r\n\
         if \"%HAD_BRAND_ALIAS%\"==\"1\" if not exist \"%INSTALL_DIR%\\BinBox Studio.exe\" copy /y \"%NEW_BIN%\" \"%INSTALL_DIR%\\BinBox Studio.exe\" >nul 2>&1\r\n\
         goto cleanup_backups\r\n\
         \r\n\
         :copy_primary_failed\r\n\
         >>\"%LOG_FILE%\" echo [%DATE% %TIME%] [cmd] sync_primary_failed exit_code=%COPY_EXIT% fallback_relaunch=%NEW_BIN%\r\n\
         set \"RELAUNCH_EXE=%NEW_BIN%\"\r\n\
         goto cleanup_backups\r\n\
         \r\n\
         :sync_siblings\r\n\
         if \"%HAD_APP_ALIAS%\"==\"1\" if not exist \"%INSTALL_DIR%\\app.exe\" copy /y \"%CURRENT_EXE%\" \"%INSTALL_DIR%\\app.exe\" >nul 2>&1\r\n\
         if \"%HAD_BRAND_ALIAS%\"==\"1\" if not exist \"%INSTALL_DIR%\\BinBox Studio.exe\" copy /y \"%CURRENT_EXE%\" \"%INSTALL_DIR%\\BinBox Studio.exe\" >nul 2>&1\r\n\
         >>\"%LOG_FILE%\" echo [%DATE% %TIME%] [cmd] direct_replace_ok target=%CURRENT_EXE%\r\n\
         \r\n\
         :cleanup_backups\r\n\
         if exist \"%INSTALL_DIR%\\app.exe.pre_update\" del /f /q \"%INSTALL_DIR%\\app.exe.pre_update\" >nul 2>&1\r\n\
         if exist \"%INSTALL_DIR%\\BinBox Studio.exe.pre_update\" del /f /q \"%INSTALL_DIR%\\BinBox Studio.exe.pre_update\" >nul 2>&1\r\n\
         del /f /q \"%INST%\" >nul 2>&1\r\n\
         \r\n\
         {relaunch_section}\r\n\
         :install_failed\r\n\
         if \"%HAD_APP_ALIAS%\"==\"1\" if not exist \"%INSTALL_DIR%\\app.exe\" if exist \"%INSTALL_DIR%\\app.exe.pre_update\" move /y \"%INSTALL_DIR%\\app.exe.pre_update\" \"%INSTALL_DIR%\\app.exe\" >nul 2>&1\r\n\
         if \"%HAD_BRAND_ALIAS%\"==\"1\" if not exist \"%INSTALL_DIR%\\BinBox Studio.exe\" if exist \"%INSTALL_DIR%\\BinBox Studio.exe.pre_update\" move /y \"%INSTALL_DIR%\\BinBox Studio.exe.pre_update\" \"%INSTALL_DIR%\\BinBox Studio.exe\" >nul 2>&1\r\n\
         del /f /q \"%INST%\" >nul 2>&1\r\n\
         >>\"%LOG_FILE%\" echo [%DATE% %TIME%] [cmd] status=install_failed exit_code=%INSTALL_EXIT%\r\n\
         exit /b %INSTALL_EXIT%\r\n",
        old_pid = cfg.old_pid,
        downloaded_bytes = cfg.downloaded_bytes,
    ))
}

/// Spawns `apply_update.cmd` with safe `cmd.exe /D /C ""path""` quoting so spaces and
/// parentheses in `%TEMP%` or user profile directories never break execution.
#[cfg(target_os = "windows")]
pub fn spawn_apply_update_script(
    script_path: &std::path::Path,
) -> Result<std::process::Child, String> {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};

    let clean_script = normalize_windows_path(script_path)?;
    // Validate there are no shell metacharacters or quotes before constructing raw_arg.
    let _ = sanitize_batch_path(&clean_script)?;

    let cmd_bin = system32_binary("cmd.exe");
    Command::new(&cmd_bin)
        .raw_arg(format!(r#"/D /C ""{clean_script}"""#))
        .current_dir(std::env::temp_dir())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
        .spawn()
        .map_err(|e| format!("Failed to spawn updater script: {e}"))
}

#[cfg(target_os = "windows")]
fn cleanup_stale_update_dirs(temp_root: &std::path::Path) {
    let cutoff = std::time::Duration::from_secs(3600);
    let Ok(entries) = std::fs::read_dir(temp_root) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if !name_str.starts_with("binbox-update-") {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if !meta.is_dir() {
            continue;
        }
        let is_old = meta
            .modified()
            .ok()
            .and_then(|m| m.elapsed().ok())
            .is_some_and(|age| age >= cutoff);
        if is_old {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// Validate a dropped image path before copying into `%TEMP%` (blocks non-images, UNC, ADS, devices, and oversized files).
pub fn validate_dropped_image_path(src: &std::path::Path) -> Result<String, String> {
    let raw = src.to_string_lossy();
    crate::fs_cmd::validate_reveal_target(&raw)?;
    if !src.is_file() {
        return Err("Dropped path is not a file".into());
    }
    let ext = src
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .filter(|e| ALLOWED_IMAGE_EXTS.contains(&e.as_str()))
        .ok_or_else(|| "Dropped file is not a supported image format".to_string())?;
    let meta = std::fs::metadata(src).map_err(|e| e.to_string())?;
    if meta.len() > MAX_DROPPED_IMAGE_BYTES {
        return Err(format!(
            "Dropped image exceeds maximum allowed size ({} MB)",
            MAX_DROPPED_IMAGE_BYTES / (1024 * 1024)
        ));
    }
    Ok(ext)
}

/// Tải bộ cài đặt từ GitHub Release về thư mục tạm riêng, kiểm tra tính toàn vẹn PE/MSI,
/// ghi nhật ký cập nhật có giới hạn dung lượng, chạy cài đặt im lặng vào đúng thư mục cài đặt
/// hiện tại và tự khởi động lại app.
#[tauri::command]
pub async fn app_download_and_install_update(
    app: tauri::AppHandle,
    download_url: String,
    asset_name: String,
) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        use std::io::Write;
        use std::os::windows::process::CommandExt;
        use std::process::Command;

        let log_path = resolve_updater_log_path(&app);
        let current_pid = std::process::id();
        let current_exe = std::env::current_exe().map_err(|e| {
            let msg = format!("Failed to determine executable path: {e}");
            append_updater_log(&log_path, &format!("error pid={current_pid} {msg}"));
            msg
        })?;

        let (validated_url, safe_name) = match validate_update_download(&download_url, &asset_name)
        {
            Ok(v) => v,
            Err(err) => {
                append_updater_log(
                    &log_path,
                    &format!(
                        "validation_rejected pid={current_pid} current_exe={} url={download_url} asset={asset_name} err={err}",
                        current_exe.display()
                    ),
                );
                return Err(err);
            }
        };

        append_updater_log(
            &log_path,
            &format!(
                "begin pid={current_pid} current_exe={} target_url={validated_url} asset={safe_name}",
                current_exe.display()
            ),
        );

        let temp_root = std::env::temp_dir();
        cleanup_stale_update_dirs(&temp_root);

        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let update_dir = temp_root.join(format!("binbox-update-{current_pid}-{nanos}"));
        std::fs::create_dir_all(&update_dir).map_err(|e| {
            let msg = format!("Failed to create staging directory: {e}");
            append_updater_log(&log_path, &format!("error pid={current_pid} {msg}"));
            msg
        })?;
        let installer_path = update_dir.join(&safe_name);
        let url_clone = validated_url.clone();
        let dest_clone = installer_path.clone();
        let name_clone = safe_name.clone();
        let log_clone = log_path.clone();

        let download_res = tauri::async_runtime::spawn_blocking(move || -> Result<u64, String> {
            let curl_bin = system32_binary("curl.exe");
            let output = Command::new(&curl_bin)
                .args([
                    "--proto",
                    "=https",
                    "--proto-redir",
                    "=https",
                    "--tlsv1.2",
                    "--connect-timeout",
                    "20",
                    "--max-time",
                    "300",
                    "-L",
                    "-f",
                    "-s",
                    "-S",
                    "--retry",
                    "2",
                    "-o",
                    &dest_clone.to_string_lossy(),
                    "--",
                    &url_clone,
                ])
                .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
                .output()
                .map_err(|e| format!("Failed to invoke curl.exe: {e}"))?;

            let stderr_text = String::from_utf8_lossy(&output.stderr).trim().to_string();
            if !output.status.success() {
                let _ = std::fs::remove_file(&dest_clone);
                let msg = if stderr_text.is_empty() {
                    format!("Download failed with exit code {:?}", output.status.code())
                } else {
                    format!(
                        "Download failed with exit code {:?}: {stderr_text}",
                        output.status.code()
                    )
                };
                append_updater_log(
                    &log_clone,
                    &format!("curl_failed exit={:?} stderr={stderr_text}", output.status.code()),
                );
                return Err(msg);
            }

            match validate_downloaded_installer(&dest_clone, &name_clone, MIN_INSTALLER_BYTES) {
                Ok(bytes) => {
                    append_updater_log(
                        &log_clone,
                        &format!("curl_ok exit=0 downloaded_bytes={bytes} asset={name_clone}"),
                    );
                    Ok(bytes)
                }
                Err(err) => {
                    let _ = std::fs::remove_file(&dest_clone);
                    append_updater_log(
                        &log_clone,
                        &format!("integrity_failed asset={name_clone} err={err}"),
                    );
                    Err(err)
                }
            }
        })
        .await
        .map_err(|e| e.to_string())?;

        let downloaded_bytes = match download_res {
            Ok(bytes) => bytes,
            Err(err) => {
                let _ = std::fs::remove_dir_all(&update_dir);
                return Err(err);
            }
        };

        let script_cfg = ApplyUpdateScriptConfig {
            old_pid: current_pid,
            current_exe: current_exe.clone(),
            installer_path: installer_path.clone(),
            asset_name: safe_name.clone(),
            log_path: log_path.clone(),
            target_url: validated_url.clone(),
            downloaded_bytes,
            relaunch: true,
        };
        let script_body = match build_apply_update_script(&script_cfg) {
            Ok(body) => body,
            Err(err) => {
                append_updater_log(&log_path, &format!("script_build_failed err={err}"));
                let _ = std::fs::remove_dir_all(&update_dir);
                return Err(err);
            }
        };

        let script_path = update_dir.join("apply_update.cmd");
        let mut script_file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&script_path)
            .map_err(|e| {
                let msg = format!("Failed to create apply_update.cmd: {e}");
                append_updater_log(&log_path, &msg);
                msg
            })?;
        script_file.write_all(script_body.as_bytes()).map_err(|e| {
            let msg = format!("Failed to write apply_update.cmd: {e}");
            append_updater_log(&log_path, &msg);
            msg
        })?;
        drop(script_file);

        let child = match spawn_apply_update_script(&script_path) {
            Ok(child) => child,
            Err(err) => {
                append_updater_log(&log_path, &format!("spawn_failed err={err}"));
                let _ = std::fs::remove_dir_all(&update_dir);
                return Err(err);
            }
        };

        append_updater_log(
            &log_path,
            &format!(
                "handoff_ok pid={current_pid} helper_pid={} script={} relaunch_target={} calling=app.exit(0)",
                child.id(),
                script_path.display(),
                current_exe.display()
            ),
        );

        app.exit(0);
        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (app, download_url, asset_name);
        Err("Auto-update installer is only supported on Windows".into())
    }
}

/// Sao chép file ảnh được kéo-thả vào terminal sang `%TEMP%\binbox-paste-<timestamp>.<ext>` và trả về đường dẫn.
#[tauri::command]
pub fn app_save_dropped_image_temp(path: String) -> Result<String, String> {
    let src = std::path::Path::new(&path);
    let ext = validate_dropped_image_path(src)?;
    let dest = next_temp_paste_path(&ext);
    std::fs::copy(src, &dest).map_err(|e| e.to_string())?;
    Ok(dest.to_string_lossy().into_owned())
}

/// Chạy tập lệnh cập nhật 1-Click (Build + Update App + Push GitHub) trong cửa sổ Console riêng.
#[tauri::command]
pub fn app_launch_dev_update() -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        use std::path::{Path, PathBuf};
        use std::process::Command;

        const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
        let is_binbox_repo_root = |dir: &Path| {
            let bat = dir.join("update.bat");
            let conf = dir.join("app").join("src-tauri").join("tauri.conf.json");
            let cargo = dir.join("app").join("src-tauri").join("Cargo.toml");
            if !bat.is_file() || !cargo.is_file() || !conf.is_file() {
                return false;
            }
            std::fs::read_to_string(&conf)
                .map(|text| text.contains("\"com.binbox.workspace\""))
                .unwrap_or(false)
        };

        let mut candidates: Vec<PathBuf> = Vec::new();
        if let Ok(cwd) = std::env::current_dir() {
            for anc in cwd.ancestors() {
                if is_binbox_repo_root(anc) {
                    candidates.push(anc.join("update.bat"));
                }
            }
        }
        if let Ok(exe) = std::env::current_exe() {
            for anc in exe.ancestors() {
                if is_binbox_repo_root(anc) {
                    candidates.push(anc.join("update.bat"));
                }
            }
        }

        let script_path = candidates
            .into_iter()
            .next()
            .ok_or_else(|| "Không tìm thấy tập lệnh update.bat trong thư mục dự án BinBox.".to_string())?;
        let canon_script = script_path.canonicalize().map_err(|e| e.to_string())?;
        let clean_script = canon_script
            .to_string_lossy()
            .strip_prefix(r"\\?\")
            .unwrap_or(&canon_script.to_string_lossy())
            .to_string();
        crate::fs_cmd::validate_reveal_target(&clean_script)?;

        let cmd_bin = system32_binary("cmd.exe");
        Command::new(&cmd_bin)
            .args(["/D", "/C", &clean_script])
            .creation_flags(CREATE_NEW_CONSOLE)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Nhớ cửa sổ có đang maximize hay không ngay trước khi vào fullscreen, để thoát ra thì
/// trả lại đúng trạng thái cũ chứ không rơi về kích thước cửa sổ nhỏ.
#[cfg(target_os = "windows")]
static WAS_MAXIMIZED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Đặt trạng thái fullscreen rõ ràng thay vì tự đảo trạng thái hiện tại.
///
/// `set_fullscreen` của Tao xếp thay đổi cửa sổ lên UI thread. Nếu hai lệnh toggle đến
/// sát nhau, lệnh sau có thể đọc trạng thái vừa được lệnh trước cập nhật rồi xếp thao tác
/// ngược lại. Lệnh idempotent này khiến sự kiện F11 trùng luôn hội tụ về cùng trạng thái.
///
/// Trên Windows còn hai chuyện nữa phải làm, và cả hai đều xoay quanh cùng một điều:
/// **`WS_MAXIMIZE` không tự mất khi ta vào fullscreen.**
///
/// 1. Cửa sổ không viền mà đang maximize thì Windows ghim nó vào `rcWork` — vùng làm việc
///    đã trừ taskbar. Cờ đó còn nguyên sau khi đổi sang fullscreen, nên mọi lần cửa sổ
///    được đo lại nó lại bị kéo về đúng vùng ấy: fullscreen mà vẫn chừa một dải trống ở
///    cạnh có taskbar. Bỏ maximize *trước* là cách duy nhất để cờ đó không còn ở đó.
/// 2. Ngay cả khi đã bỏ, `SetWindowPos` cuối cùng vẫn đáng gọi: nó nói thẳng hình chữ
///    nhật là `rcMonitor` — cả màn hình — nên không phụ thuộc vào việc Tao chọn cái nào.
#[tauri::command]
pub fn app_window_set_fullscreen(
    window: tauri::Window,
    fullscreen: bool,
) -> Result<bool, String> {
    #[cfg(target_os = "windows")]
    if fullscreen {
        let maximized = window.is_maximized().unwrap_or(false);
        WAS_MAXIMIZED.store(maximized, std::sync::atomic::Ordering::Relaxed);
        if maximized {
            window.unmaximize().map_err(|e| e.to_string())?;
        }
    }

    window
        .set_fullscreen(fullscreen)
        .map_err(|e| e.to_string())?;

    #[cfg(target_os = "windows")]
    {
        if fullscreen {
            if let Ok(hwnd) = win::hwnd_of(&window) {
                win::cover_monitor(hwnd);
            }
        } else if WAS_MAXIMIZED.swap(false, std::sync::atomic::Ordering::Relaxed) {
            window.maximize().map_err(|e| e.to_string())?;
        }
    }

    Ok(fullscreen)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn validate_update_download_allows_official_binbox_releases_only() {
        let (url, name) = validate_update_download(
            "https://github.com/Harilowji/BinBox/releases/download/v0.2.7/BinBox.Studio_0.2.7_x64-setup.exe",
            "BinBox.Studio_0.2.7_x64-setup.exe",
        )
        .unwrap();
        assert!(url.contains("/Harilowji/BinBox/releases/download/"));
        assert_eq!(name, "BinBox.Studio_0.2.7_x64-setup.exe");

        assert!(validate_update_download(
            "https://github.com/Harilowji/BinBox/releases/download/v0.2.7/BinBox.Studio_0.2.7_x64_en-US.msi",
            "BinBox.Studio_0.2.7_x64_en-US.msi",
        )
        .is_ok());

        for (bad_url, bad_name) in [
            // Foreign GitHub repository (supply-chain hijack)
            (
                "https://github.com/attacker/malware/releases/download/v1.0/setup.exe",
                "setup.exe",
            ),
            // Plain HTTP downgrade
            (
                "http://github.com/Harilowji/BinBox/releases/download/v0.2.7/setup.exe",
                "setup.exe",
            ),
            // Untrusted host
            ("https://evil.example.com/setup.exe", "setup.exe"),
            // Path traversal in asset filename
            (
                "https://github.com/Harilowji/BinBox/releases/download/v0.2.7/setup.exe",
                "..\\..\\evil.exe",
            ),
            (
                "https://github.com/Harilowji/BinBox/releases/download/v0.2.7/setup.exe",
                "../evil.exe",
            ),
            // Disallowed script extension
            (
                "https://github.com/Harilowji/BinBox/releases/download/v0.2.7/run.cmd",
                "run.cmd",
            ),
            // Credentials embedded in URL
            (
                "https://user:pass@github.com/Harilowji/BinBox/releases/download/v0.2.7/setup.exe",
                "setup.exe",
            ),
        ] {
            assert!(
                validate_update_download(bad_url, bad_name).is_err(),
                "expected rejection for ({bad_url}, {bad_name})"
            );
        }
    }

    #[test]
    fn sanitize_batch_path_escapes_percent_and_blocks_shell_metachars() {
        assert_eq!(
            sanitize_batch_path(r"C:\Users\100%Dev\BinBox Studio.exe").unwrap(),
            r"C:\Users\100%%Dev\BinBox Studio.exe"
        );
        for dangerous in [
            r#"C:\bad"quote\app.exe"#,
            "C:\\bad&calc\\app.exe",
            "C:\\bad|pipe\\app.exe",
            "C:\\bad\nline\\app.exe",
        ] {
            assert!(
                sanitize_batch_path(dangerous).is_err(),
                "expected batch metachar rejection: {dangerous}"
            );
        }
    }

    #[test]
    fn validate_dropped_image_path_allows_images_and_blocks_executables_and_unc() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("binbox_drop_test_{nanos}"));
        fs::create_dir_all(&dir).unwrap();

        let png = dir.join("shot.png");
        let exe = dir.join("payload.exe");
        fs::write(&png, b"\x89PNG\r\n\x1a\n").unwrap();
        fs::write(&exe, b"MZ").unwrap();

        assert_eq!(validate_dropped_image_path(&png).unwrap(), "png");
        assert!(validate_dropped_image_path(&exe).is_err());
        assert!(validate_dropped_image_path(std::path::Path::new(r"\\server\share\shot.png")).is_err());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn checked_rgba_len_rejects_zero_and_oversized_dimensions() {
        assert_eq!(checked_rgba_len(100, 50).unwrap(), 20_000);
        assert!(checked_rgba_len(0, 50).is_err());
        assert!(checked_rgba_len(20_000, 20_000).is_err());
        assert!(checked_rgba_len(u32::MAX, u32::MAX).is_err());
    }

    #[test]
    fn format_utc_timestamp_and_normalize_windows_path_work() {
        assert_eq!(format_utc_timestamp(0), "1970-01-01T00:00:00Z");
        assert_eq!(format_utc_timestamp(1_709_251_199), "2024-02-29T23:59:59Z");

        assert_eq!(
            normalize_windows_path(std::path::Path::new(r"\\?\C:\Users\Shadow\BinBox Studio\"))
                .unwrap(),
            r"C:\Users\Shadow\BinBox Studio"
        );
        assert!(normalize_windows_path(std::path::Path::new(r"\\server\share\app.exe")).is_err());
        assert!(
            normalize_windows_path(std::path::Path::new(r"\\?\UNC\server\share\app.exe")).is_err()
        );
    }
}
