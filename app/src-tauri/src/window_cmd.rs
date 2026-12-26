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
const MAX_DROPPED_IMAGE_BYTES: u64 = 50 * 1024 * 1024; // 50 MB
const ALLOWED_IMAGE_EXTS: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "webp", "bmp", "ico", "tif", "tiff", "avif",
];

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
            fn GlobalLock(hMem: *mut std::ffi::c_void) -> *mut u16;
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
                let max_units = GlobalSize(h) / std::mem::size_of::<u16>();
                let ptr = GlobalLock(h);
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
            return Ok(text);
        }
    }
    #[allow(unreachable_code)]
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
            fn GlobalLock(hMem: *mut std::ffi::c_void) -> *mut u16;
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
            let ptr = GlobalLock(h);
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

#[cfg(target_os = "windows")]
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

#[cfg(target_os = "windows")]
fn encode_rgba_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    if width == 0 || height == 0 || rgba.len() != (width as usize) * (height as usize) * 4 {
        return Err("Invalid RGBA buffer dimensions".into());
    }

    fn crc32(data: &[u8]) -> u32 {
        let mut crc: u32 = 0xFFFF_FFFF;
        for &b in data {
            crc ^= b as u32;
            for _ in 0..8 {
                let mask = (crc & 1).wrapping_neg();
                crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
            }
        }
        !crc
    }

    fn adler32(data: &[u8]) -> u32 {
        const MOD: u32 = 65521;
        let mut a: u32 = 1;
        let mut b: u32 = 0;
        for &byte in data {
            a = (a + byte as u32) % MOD;
            b = (b + a) % MOD;
        }
        (b << 16) | a
    }

    fn push_chunk(out: &mut Vec<u8>, tag: &[u8; 4], payload: &[u8]) {
        out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        let start = out.len();
        out.extend_from_slice(tag);
        out.extend_from_slice(payload);
        let crc = crc32(&out[start..]);
        out.extend_from_slice(&crc.to_be_bytes());
    }

    let row_bytes = (width as usize) * 4;
    let mut scanlines = Vec::with_capacity((row_bytes + 1) * (height as usize));
    for y in 0..(height as usize) {
        scanlines.push(0); // filter type 0 (None)
        let row_start = y * row_bytes;
        scanlines.extend_from_slice(&rgba[row_start..row_start + row_bytes]);
    }

    // Wrap raw scanlines in zlib stored DEFLATE blocks (no compression).
    let mut zlib = Vec::with_capacity(scanlines.len() + 64);
    zlib.push(0x78);
    zlib.push(0x01);
    let mut offset = 0usize;
    while offset < scanlines.len() {
        let remaining = scanlines.len() - offset;
        let chunk_len = remaining.min(65535);
        let is_last = offset + chunk_len == scanlines.len();
        zlib.push(if is_last { 0x01 } else { 0x00 });
        let len_u16 = chunk_len as u16;
        zlib.extend_from_slice(&len_u16.to_le_bytes());
        zlib.extend_from_slice(&(!len_u16).to_le_bytes());
        zlib.extend_from_slice(&scanlines[offset..offset + chunk_len]);
        offset += chunk_len;
    }
    zlib.extend_from_slice(&adler32(&scanlines).to_be_bytes());

    let mut png = Vec::with_capacity(zlib.len() + 64);
    png.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]);

    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&width.to_be_bytes());
    ihdr[4..8].copy_from_slice(&height.to_be_bytes());
    ihdr[8] = 8; // bit depth
    ihdr[9] = 6; // color type RGBA
    push_chunk(&mut png, b"IHDR", &ihdr);
    push_chunk(&mut png, b"IDAT", &zlib);
    push_chunk(&mut png, b"IEND", &[]);
    Ok(png)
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
            return Ok(has_img);
        }
    }
    #[allow(unreachable_code)]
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
            fn GlobalLock(hMem: *mut std::ffi::c_void) -> *mut u16;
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
        return Err("No image found in Windows clipboard".into());
    }
    #[allow(unreachable_code)]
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
        fn GlobalLock(hMem: *mut std::ffi::c_void) -> *mut u16;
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
                let ptr = GlobalLock(h) as *const u8;
                if !ptr.is_null() && size > 0 {
                    let bytes = std::slice::from_raw_parts(ptr, size).to_vec();
                    let _ = GlobalUnlock(h);
                    drop(clip);
                    let img = image::load_from_memory(&bytes).map_err(|e| e.to_string())?;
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
                let size = GlobalSize(h);
                let ptr = GlobalLock(h) as *const u8;
                let mut first_image: Option<std::path::PathBuf> = None;
                if !ptr.is_null() && size >= 20 {
                    // DROPFILES struct: pFiles (u32 at 0), pt (8 bytes), fNC (i32), fWide (i32 at 16)
                    let p_files = u32::from_le_bytes([*ptr, *ptr.add(1), *ptr.add(2), *ptr.add(3)]) as usize;
                    let f_wide = i32::from_le_bytes([*ptr.add(16), *ptr.add(17), *ptr.add(18), *ptr.add(19)]) != 0;
                    if p_files < size && f_wide {
                        let wide_ptr = ptr.add(p_files) as *const u16;
                        let max_u16 = (size - p_files) / 2;
                        let mut idx = 0usize;
                        while idx < max_u16 {
                            let mut len = 0usize;
                            while idx + len < max_u16 && *wide_ptr.add(idx + len) != 0 {
                                len += 1;
                            }
                            if len == 0 {
                                break;
                            }
                            let path_str = String::from_utf16_lossy(std::slice::from_raw_parts(wide_ptr.add(idx), len));
                            let candidate = std::path::PathBuf::from(path_str);
                            if candidate.is_file() && is_image_ext(&candidate) {
                                first_image = Some(candidate);
                                break;
                            }
                            idx += len + 1;
                        }
                    }
                }
                if !ptr.is_null() {
                    let _ = GlobalUnlock(h);
                }
                if let Some(img_path) = first_image {
                    drop(clip);
                    let img = image::open(&img_path).map_err(|e| e.to_string())?;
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
        return Err("Too many clipboard_temp_*.jpg files in home directory".into());
    }
    #[allow(unreachable_code)]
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

    Ok((parsed.to_string(), trimmed_name.to_string()))
}

#[cfg(any(target_os = "windows", test))]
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

/// Validate a dropped image path before copying into `%TEMP%` (blocks non-images, UNC, and oversized files).
pub fn validate_dropped_image_path(src: &std::path::Path) -> Result<String, String> {
    let raw = src.to_string_lossy();
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with(r"\\") || trimmed.starts_with("//") {
        return Err("Blocked empty or UNC dropped path".into());
    }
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

/// Tải bộ cài đặt từ GitHub Release về `%TEMP%\binbox-update\`, chạy cài đặt im lặng và tự khởi động lại app.
#[tauri::command]
pub async fn app_download_and_install_update(
    app: tauri::AppHandle,
    download_url: String,
    asset_name: String,
) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        use std::process::Command;

        let (validated_url, safe_name) = validate_update_download(&download_url, &asset_name)?;

        let update_dir = std::env::temp_dir().join("binbox-update");
        std::fs::create_dir_all(&update_dir).map_err(|e| e.to_string())?;
        let installer_path = update_dir.join(&safe_name);
        let url_clone = validated_url.clone();
        let dest_clone = installer_path.clone();

        tauri::async_runtime::spawn_blocking(move || -> Result<(), String> {
            let status = Command::new("curl.exe")
                .args([
                    "--proto",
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
                    &url_clone,
                ])
                .creation_flags(0x08000000) // CREATE_NO_WINDOW
                .status()
                .map_err(|e| format!("Failed to invoke curl.exe: {e}"))?;
            if !status.success() {
                return Err(format!("Download failed with exit code {:?}", status.code()));
            }
            let meta = std::fs::metadata(&dest_clone).map_err(|e| e.to_string())?;
            if meta.len() < 500_000 {
                return Err("Downloaded installer is unexpectedly small".into());
            }
            Ok(())
        })
        .await
        .map_err(|e| e.to_string())??;

        let raw_exe_path = std::env::current_exe()
            .map(|p| p.to_string_lossy().into_owned())
            .map_err(|e| format!("Failed to determine executable path: {e}"))?;
        let exe_path = sanitize_batch_path(&raw_exe_path)?;
        let inst_str = sanitize_batch_path(&installer_path.to_string_lossy())?;
        let install_cmd = if safe_name.to_ascii_lowercase().ends_with(".msi") {
            format!(r#"msiexec /i "{inst_str}" /passive /norestart"#)
        } else {
            format!(r#"start /wait "" "{inst_str}" /S"#)
        };

        let script_path = update_dir.join("apply_update.cmd");
        let script_body = format!(
            "@echo off\r\n\
             timeout /t 2 /nobreak >nul\r\n\
             {install_cmd}\r\n\
             start \"\" \"{exe_path}\"\r\n\
             del /f /q \"{inst_str}\" >nul 2>&1\r\n"
        );
        std::fs::write(&script_path, script_body).map_err(|e| e.to_string())?;

        Command::new("cmd")
            .args(["/c", &script_path.to_string_lossy()])
            .creation_flags(0x08000000) // CREATE_NO_WINDOW
            .spawn()
            .map_err(|e| e.to_string())?;

        app.exit(0);
        return Ok(());
    }
    #[allow(unreachable_code)]
    Err("Auto-update installer is only supported on Windows".into())
}

/// Sao chép file ảnh được kéo-thả vào terminal sang `%TEMP%\binbox-paste-<timestamp>.<ext>` và trả về đường dẫn.
#[tauri::command]
pub fn app_save_dropped_image_temp(path: String) -> Result<String, String> {
    let src = std::path::Path::new(&path);
    let ext = validate_dropped_image_path(src)?;
    #[cfg(target_os = "windows")]
    let dest = next_temp_paste_path(&ext);
    #[cfg(not(target_os = "windows"))]
    let dest = std::env::temp_dir().join(format!("binbox-paste.{}", ext));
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
            dir.join("update.bat").is_file()
                && dir.join("app").join("src-tauri").join("Cargo.toml").is_file()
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

        Command::new("cmd")
            .args(["/C", &script_path.to_string_lossy()])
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
}
