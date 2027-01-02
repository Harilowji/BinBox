use anyhow::{anyhow, Result};
use portable_pty::{native_pty_system, Child, CommandBuilder, MasterPty, PtySize};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Duration;
use tauri::ipc::{Channel, InvokeResponseBody};

pub type SessionId = u32;

/// Số chunk tối đa được phép "đang bay" giữa Rust và xterm.js.
/// Tăng lên 64 để hỗ trợ lượng stream lớn mượt mà không gây nghẽn UI, nhưng vẫn chặn phình RAM.
const MAX_IN_FLIGHT: usize = 64;

const READ_BUF: usize = 1 << 16;
/// Số chunk tối đa giữa thread đọc ConPTY và thread gom/gửi IPC.
const PIPE_QUEUE_CAP: usize = 32;
/// Giới hạn hàng đợi stdin để tiến trình con bị treo không làm phình bộ nhớ.
const WRITE_QUEUE_CAP: usize = 64;
/// Số nhịp flush liên tiếp giữ lại tail UTF-8 dang dở trước khi xả (tránh kẹt byte nhị phân lẻ).
const MAX_STALE_UTF8_TICKS: u8 = 2;
/// Prevent ConPTY `COORD` (`i16`) wraparound or excessive screen-buffer allocation.
pub const MAX_PTY_ROWS: u16 = 500;
pub const MAX_PTY_COLS: u16 = 500;
/// Upper bound per single `pty_write` IPC call (2 MiB).
pub const MAX_PTY_WRITE_BYTES: usize = 2 * 1024 * 1024;

pub fn clamp_pty_dimensions(rows: u16, cols: u16) -> (u16, u16) {
    (rows.clamp(1, MAX_PTY_ROWS), cols.clamp(1, MAX_PTY_COLS))
}

/// Validates optional `cwd` / `shell` strings passed over IPC so `Path::is_dir` or
/// `spawn_command` can never initiate an SMB/UNC connection or hang on a Windows device path.
pub fn sanitize_pty_path_input(raw: Option<&str>) -> Option<String> {
    let trimmed = raw?.trim();
    if trimmed.is_empty()
        || trimmed.chars().any(|c| c.is_control())
        || crate::fs_cmd::is_unc_path(trimmed)
        || crate::fs_cmd::has_ntfs_ads_colon(trimmed)
        || crate::fs_cmd::check_no_windows_device(trimmed).is_err()
    {
        return None;
    }
    Some(trimmed.to_string())
}

/// Trả về độ dài prefix lớn nhất `<= bytes.len()` không cắt ngang một ký tự UTF-8 đa byte
/// hợp lệ đang dang dở ở cuối slice (tiếng Việt 2–3 byte, emoji/CJK 4 byte).
///
/// Mọi chuỗi ASCII, UTF-8 hoàn chỉnh, ANSI escape hoặc byte hỏng/nhị phân không thể trở thành
/// UTF-8 hợp lệ dù có thêm byte sau đều được đưa vào prefix để luồng không bao giờ bị treo.
pub fn utf8_safe_prefix_len(bytes: &[u8]) -> usize {
    let len = bytes.len();
    if len == 0 {
        return 0;
    }

    let lookback = len.min(3);
    let mut start = None;
    for offset in 1..=lookback {
        let idx = len - offset;
        if (bytes[idx] & 0xC0) != 0x80 {
            start = Some(idx);
            break;
        }
    }

    let Some(lead_idx) = start else {
        return len;
    };

    let tail = &bytes[lead_idx..];
    let first = tail[0];
    let expected = match first {
        0x00..=0x7F => 1,
        0xC2..=0xDF => 2,
        0xE0..=0xEF => 3,
        0xF0..=0xF4 => 4,
        _ => return len,
    };

    if tail.len() >= expected {
        return len;
    }

    if tail.len() >= 2 {
        let b1 = tail[1];
        let valid_b1 = match first {
            0xE0 => (0xA0..=0xBF).contains(&b1),
            0xED => (0x80..=0x9F).contains(&b1),
            0xF0 => (0x90..=0xBF).contains(&b1),
            0xF4 => (0x80..=0x8F).contains(&b1),
            _ => (0x80..=0xBF).contains(&b1),
        };
        if !valid_b1 {
            return len;
        }
    }
    if tail.len() == 3 && (tail[2] & 0xC0) != 0x80 {
        return len;
    }

    lead_idx
}

/// Bộ đệm gom luồng byte PTY đảm bảo không bao giờ cắt ngang ranh giới ký tự UTF-8 đa byte.
#[derive(Default)]
pub struct Utf8StreamSplitter {
    buf: Vec<u8>,
}

impl Utf8StreamSplitter {
    pub fn with_capacity(cap: usize) -> Self {
        Self { buf: Vec::with_capacity(cap) }
    }

    pub fn push(&mut self, bytes: &[u8]) {
        self.buf.extend_from_slice(bytes);
    }

    pub fn len(&self) -> usize {
        self.buf.len()
    }

    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

    /// Trích phần tiền tố an toàn biên UTF-8, giữ lại tối đa 1–3 byte UTF-8 dang dở cho chunk sau.
    pub fn take_safe(&mut self) -> Option<Vec<u8>> {
        let safe_len = utf8_safe_prefix_len(&self.buf);
        if safe_len == 0 {
            return None;
        }
        if safe_len == self.buf.len() {
            let cap = self.buf.capacity().min(READ_BUF);
            Some(std::mem::replace(&mut self.buf, Vec::with_capacity(cap)))
        } else {
            let remainder = self.buf.split_off(safe_len);
            Some(std::mem::replace(&mut self.buf, remainder))
        }
    }

    /// Xả toàn bộ byte còn sót (khi EOF hoặc byte lẻ không thuộc chuỗi UTF-8 hợp lệ).
    pub fn flush_all(&mut self) -> Option<Vec<u8>> {
        if self.buf.is_empty() {
            return None;
        }
        Some(std::mem::take(&mut self.buf))
    }
}

/// Windows Job Object gắn `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` cho từng PTY session.
/// Khi đóng pane, thoát app hoặc kể cả app crash đột ngột, kernel Windows tự thu dọn
/// toàn bộ cây tiến trình con (shell + node/python/AI agent con), không để sót zombie.
#[cfg(windows)]
pub struct ProcessJob {
    handle: *mut std::ffi::c_void,
}

#[cfg(windows)]
unsafe impl Send for ProcessJob {}
#[cfg(windows)]
unsafe impl Sync for ProcessJob {}

#[cfg(windows)]
impl ProcessJob {
    pub fn new_kill_on_close() -> Option<Self> {
        #[repr(C)]
        struct JobObjectBasicLimitInformation {
            per_process_user_time_limit: i64,
            per_job_user_time_limit: i64,
            limit_flags: u32,
            minimum_working_set_size: usize,
            maximum_working_set_size: usize,
            active_process_limit: u32,
            affinity: usize,
            priority_class: u32,
            scheduling_class: u32,
        }

        #[repr(C)]
        struct IoCounters {
            read_operation_count: u64,
            write_operation_count: u64,
            other_operation_count: u64,
            read_transfer_count: u64,
            write_transfer_count: u64,
            other_transfer_count: u64,
        }

        #[repr(C)]
        struct JobObjectExtendedLimitInformation {
            basic_limit_information: JobObjectBasicLimitInformation,
            io_info: IoCounters,
            process_memory_limit: usize,
            job_memory_limit: usize,
            peak_process_memory_used: usize,
            peak_job_memory_used: usize,
        }

        extern "system" {
            fn CreateJobObjectW(
                lp_job_attributes: *const std::ffi::c_void,
                lp_name: *const u16,
            ) -> *mut std::ffi::c_void;
            fn SetInformationJobObject(
                h_job: *mut std::ffi::c_void,
                job_object_information_class: u32,
                lp_job_object_information: *const std::ffi::c_void,
                cb_job_object_information_length: u32,
            ) -> i32;
            fn CloseHandle(h_object: *mut std::ffi::c_void) -> i32;
        }

        const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS: u32 = 9;
        const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x0000_2000;

        unsafe {
            let handle = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if handle.is_null() {
                return None;
            }
            let mut info: JobObjectExtendedLimitInformation = std::mem::zeroed();
            info.basic_limit_information.limit_flags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let ok = SetInformationJobObject(
                handle,
                JOB_OBJECT_EXTENDED_LIMIT_INFORMATION_CLASS,
                &info as *const _ as *const std::ffi::c_void,
                std::mem::size_of::<JobObjectExtendedLimitInformation>() as u32,
            );
            if ok == 0 {
                let _ = CloseHandle(handle);
                return None;
            }
            Some(Self { handle })
        }
    }

    pub fn assign_pid(&self, pid: u32) -> bool {
        if self.handle.is_null() || pid == 0 {
            return false;
        }
        extern "system" {
            fn OpenProcess(
                dw_desired_access: u32,
                b_inherit_handle: i32,
                dw_process_id: u32,
            ) -> *mut std::ffi::c_void;
            fn AssignProcessToJobObject(
                h_job: *mut std::ffi::c_void,
                h_process: *mut std::ffi::c_void,
            ) -> i32;
            fn CloseHandle(h_object: *mut std::ffi::c_void) -> i32;
        }

        const PROCESS_TERMINATE: u32 = 0x0001;
        const PROCESS_SET_QUOTA: u32 = 0x0100;

        unsafe {
            let proc_handle = OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, 0, pid);
            if proc_handle.is_null() {
                return false;
            }
            let assigned = AssignProcessToJobObject(self.handle, proc_handle) != 0;
            let _ = CloseHandle(proc_handle);
            assigned
        }
    }

    pub fn terminate(&self) {
        if self.handle.is_null() {
            return;
        }
        extern "system" {
            fn TerminateJobObject(h_job: *mut std::ffi::c_void, u_exit_code: u32) -> i32;
        }
        unsafe {
            let _ = TerminateJobObject(self.handle, 1);
        }
    }
}

#[cfg(windows)]
impl Drop for ProcessJob {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            self.terminate();
            extern "system" {
                fn CloseHandle(h_object: *mut std::ffi::c_void) -> i32;
            }
            unsafe {
                let _ = CloseHandle(self.handle);
            }
            self.handle = std::ptr::null_mut();
        }
    }
}

#[cfg(not(windows))]
pub struct ProcessJob;

#[cfg(not(windows))]
impl ProcessJob {
    pub fn new_kill_on_close() -> Option<Self> {
        Some(Self)
    }

    pub fn assign_pid(&self, _pid: u32) -> bool {
        true
    }

    pub fn terminate(&self) {}
}

struct FlowState {
    in_flight: usize,
    closed: bool,
}

/// Cửa sổ trượt backpressure: chặn luồng gửi PTY khi webview xử lý chưa kịp,
/// và lập tức thức dậy trả `false` ngay khi session bị đóng hoặc kênh IPC ngắt.
struct Flow {
    state: Mutex<FlowState>,
    cv: Condvar,
}

impl Flow {
    fn new() -> Self {
        Flow {
            state: Mutex::new(FlowState { in_flight: 0, closed: false }),
            cv: Condvar::new(),
        }
    }

    fn acquire(&self) -> bool {
        // xterm acknowledges every frame, including short echoes. A suspended webview
        // must not accumulate unbounded IPC data by granting itself timeout credits.
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut st = self.cv.wait_while(st, |s| !s.closed && s.in_flight >= MAX_IN_FLIGHT)
            .unwrap_or_else(|e| e.into_inner());
        if st.closed {
            return false;
        }
        st.in_flight += 1;
        true
    }

    fn release(&self, k: usize) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.in_flight = st.in_flight.saturating_sub(k);
        self.cv.notify_all();
    }

    fn close(&self) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.closed = true;
        self.cv.notify_all();
    }
}

pub struct PtySession {
    inner: Arc<SessionInner>,
}

struct SessionInner {
    master: Mutex<Option<Box<dyn MasterPty + Send>>>,
    tx_write: Mutex<Option<std::sync::mpsc::SyncSender<Vec<u8>>>>,
    process: Mutex<Option<(Box<dyn Child + Send + Sync>, Option<ProcessJob>)>>,
    flow: Flow,
    alive: Arc<AtomicBool>,
}

impl SessionInner {
    fn shutdown(self: &Arc<Self>, wait_sync: bool) {
        self.alive.store(false, Ordering::Release);
        self.flow.close();
        self.tx_write.lock().unwrap_or_else(|e| e.into_inner()).take();
        // EOF, IPC failure and explicit close compete for one cleanup owner.
        let process = self.process.lock().unwrap_or_else(|e| e.into_inner()).take();
        let Some((mut child, job)) = process else { return };
        let inner = Arc::clone(self);
        let finish = move || {
            drop(job); // KILL_ON_JOB_CLOSE, including descendants
            if !matches!(child.try_wait(), Ok(Some(_))) {
                let _ = child.kill();
            }
            let master = inner.master.lock().unwrap_or_else(|e| e.into_inner()).take();
            drop(master);
            let _ = child.wait();
        };
        if wait_sync {
            finish();
        } else {
            std::thread::spawn(finish);
        }
    }
}

fn pump_output(
    mut reader: impl Read,
    tx: std::sync::mpsc::SyncSender<Vec<u8>>,
    alive: &AtomicBool,
) {
    let mut chunk = vec![0u8; READ_BUF];
    while alive.load(Ordering::Acquire) {
        match reader.read(&mut chunk) {
            Ok(0) | Err(_) => return,
            Ok(n) => {
                if tx.send(chunk[..n].to_vec()).is_err() {
                    break;
                }
            }
        }
    }
    // ClosePseudoConsole can wait for its final pipe writes on Windows 10/11.
    // The master owns another read handle, so dropping this clone isn't enough.
    drop(tx);
    let _ = std::io::copy(&mut reader, &mut std::io::sink());
}

static DEFAULT_SHELL: OnceLock<String> = OnceLock::new();

fn is_runnable_shell(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(target_os = "windows")]
    {
        // App Execution Alias (như WindowsApps\pwsh.exe khi chưa cài PowerShell 7 thật) là reparse point
        // 0 byte và báo lỗi "The system cannot find the file specified" lúc CreateProcess.
        if meta.len() == 0 {
            use std::os::windows::process::CommandExt;
            use std::process::{Command, Stdio};
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            let stem = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let mut probe = Command::new(path);
            if stem == "pwsh" || stem == "powershell" {
                probe.args(["-NoLogo", "-NoProfile", "-Command", "exit 0"]);
            } else if stem == "cmd" {
                probe.args(["/C", "exit 0"]);
            } else {
                probe.arg("--version");
            }
            return probe
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .creation_flags(CREATE_NO_WINDOW)
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
        }
    }
    true
}

#[cfg(target_os = "windows")]
fn windows_powershell_fallback() -> String {
    let sys_root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_string());
    let candidate = PathBuf::from(sys_root)
        .join("System32")
        .join("WindowsPowerShell")
        .join("v1.0")
        .join("powershell.exe");
    if is_runnable_shell(&candidate) {
        candidate.to_string_lossy().into_owned()
    } else {
        "powershell.exe".to_string()
    }
}

#[cfg(not(target_os = "windows"))]
fn windows_powershell_fallback() -> String {
    "/bin/sh".to_string()
}

#[cfg(target_os = "windows")]
fn windows_cmd_fallback() -> String {
    let sys_root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_string());
    let candidate = PathBuf::from(sys_root).join("System32").join("cmd.exe");
    if is_runnable_shell(&candidate) {
        candidate.to_string_lossy().into_owned()
    } else {
        "cmd.exe".to_string()
    }
}

#[cfg(target_os = "windows")]
fn resolve_runnable_in_path(name: &str) -> Option<String> {
    let paths = std::env::var_os("PATH")?;
    let has_ext = Path::new(name).extension().is_some();
    for dir in std::env::split_paths(&paths) {
        let direct = dir.join(name);
        if is_runnable_shell(&direct) {
            return Some(direct.to_string_lossy().into_owned());
        }
        if !has_ext {
            let with_exe = dir.join(format!("{name}.exe"));
            if is_runnable_shell(&with_exe) {
                return Some(with_exe.to_string_lossy().into_owned());
            }
        }
    }
    None
}

/// pwsh 7 thật chạy được nếu có, không thì Windows PowerShell 5.1, sau cùng là cmd.exe.
pub fn default_shell() -> String {
    DEFAULT_SHELL
        .get_or_init(|| {
            #[cfg(target_os = "windows")]
            {
                let mut candidates: Vec<PathBuf> = Vec::new();
                if let Some(paths) = std::env::var_os("PATH") {
                    for d in std::env::split_paths(&paths) {
                        candidates.push(d.join("pwsh.exe"));
                    }
                }
                if let Ok(pf) = std::env::var("ProgramFiles") {
                    candidates.push(PathBuf::from(&pf).join("PowerShell").join("7").join("pwsh.exe"));
                    candidates.push(
                        PathBuf::from(&pf).join("PowerShell").join("7-preview").join("pwsh.exe"),
                    );
                }
                for path in &candidates {
                    if is_runnable_shell(path) {
                        return path.to_string_lossy().into_owned();
                    }
                }

                let mut ps_candidates: Vec<PathBuf> = Vec::new();
                if let Some(paths) = std::env::var_os("PATH") {
                    for d in std::env::split_paths(&paths) {
                        ps_candidates.push(d.join("powershell.exe"));
                    }
                }
                let ps_fallback = PathBuf::from(windows_powershell_fallback());
                ps_candidates.push(ps_fallback);
                for path in &ps_candidates {
                    if is_runnable_shell(path) {
                        return path.to_string_lossy().into_owned();
                    }
                }

                windows_cmd_fallback()
            }
            #[cfg(not(target_os = "windows"))]
            {
                for c in ["zsh", "bash", "sh"] {
                    if let Some(paths) = std::env::var_os("PATH") {
                        for d in std::env::split_paths(&paths) {
                            let p = d.join(c);
                            if is_runnable_shell(&p) {
                                return p.to_string_lossy().into_owned();
                            }
                        }
                    }
                }
                "/bin/sh".to_string()
            }
        })
        .clone()
}

fn build_shell_command(shell: &str, cwd: Option<&str>) -> CommandBuilder {
    let lower_shell = shell.to_ascii_lowercase();
    let mut cmd = CommandBuilder::new(shell);
    if lower_shell.contains("powershell") || lower_shell.contains("pwsh") {
        // Prompt phát OSC 133 A/B/D. Còn C — "lệnh bắt đầu chạy" — phải phát từ chỗ
        // người dùng bấm Enter, và `AddToHistoryHandler` là hook chạy đúng lúc đó.
        // Nhờ C mà thanh tiêu đề panel gọi được tên app đang chạy thay vì luôn "pwsh".
        //
        // Đã thử `AddToHistoryHandler` trước và phải bỏ: PSReadLine gọi nó thêm một
        // lượt khi **nạp file lịch sử lúc khởi động**, nên panel vừa mở đã tưởng đang
        // chạy lệnh cuối của phiên trước (đo được: tiêu đề hiện "Start-Sleep" ngay khi
        // mở). Bám vào phím Enter thì chỉ có người gõ mới kích hoạt được.
        //
        // Phải tự kiểm cú pháp trước khi phát: Enter giữa một khối chưa đóng ngoặc là
        // xuống dòng chứ không phải chạy lệnh, phát C ở đó thì panel kẹt "đang chạy"
        // vĩnh viễn vì chẳng bao giờ có D tương ứng.
        let mut script = String::from(
            r#"[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; [Console]::InputEncoding = [System.Text.Encoding]::UTF8; $OutputEncoding = [System.Text.Encoding]::UTF8; $global:__prompt_orig = $function:prompt; function prompt { $exit = if ($?) { 0 } elseif ($LASTEXITCODE) { $LASTEXITCODE } else { 1 }; $e = [char]27; $cwd = $executionContext.SessionState.Path.CurrentLocation.Path.Replace('%','%25').Replace('#','%23').Replace(' ','%20').Replace([char]92,'/'); [Console]::Write("$e]133;D;$exit`a$e]7;file:///$cwd`a$e]133;A`a"); $p = if ($global:__prompt_orig) { & $global:__prompt_orig } else { "PS $($executionContext.SessionState.Path.CurrentLocation)> " }; [Console]::Write("$e]133;B`a"); return $p }; try { Set-PSReadLineKeyHandler -Chord Enter -ScriptBlock { $l = $null; $c = $null; [Microsoft.PowerShell.PSConsoleReadLine]::GetBufferState([ref]$l, [ref]$c); [Microsoft.PowerShell.PSConsoleReadLine]::AcceptLine(); if ($l -and $l.Trim()) { $errs = $null; [void][System.Management.Automation.Language.Parser]::ParseInput($l, [ref]$null, [ref]$errs); if (-not ($errs | Where-Object { $_.IncompleteInput })) { $e = [char]27; $one = $l -replace '[\x00-\x1f\x7f-\x9f]', ' '; [Console]::Write("$e]133;C;$one`a") } } } } catch {}"#,
        );
        // Windows PowerShell 5.1 (rơi về khi không có `pwsh` trên PATH) không có `$PSStyle`
        // — tính năng của PowerShell 7.2+ — nên `Get-ChildItem`/`dir`/`ls` ra chữ trắng
        // trơn, không một mã ANSI nào.
        //
        // Đè alias `ls`/`dir` sang một hàm tự in màu, dùng toán tử -in thay cho regex
        // chứa ký tự pipe '|' để không bao giờ bị lỗi CommandNotFoundException khi PowerShell phân tích dòng lệnh.
        script.push_str(
            r#"; if (-not $PSStyle) { function global:Show-ColorDir { $items = Get-ChildItem @args; $isTerm = $MyInvocation.PipelinePosition -ge $MyInvocation.PipelineLength; if (-not $isTerm) { return $items }; $e = [char]27; foreach ($i in $items) { $n = $i.Name; $ext = if ($i.Extension) { $i.Extension.ToLower() } else { '' }; if ($i.PSIsContainer) { Write-Host "$e[1;34m$n$e[0m" } elseif ($ext -in '.exe','.bat','.cmd','.ps1','.psm1') { Write-Host "$e[1;32m$n$e[0m" } elseif ($ext -in '.zip','.7z','.rar','.gz','.tar') { Write-Host "$e[1;31m$n$e[0m" } else { Write-Host $n } } }; Set-Alias -Name ls -Value Show-ColorDir -Scope Global -Option AllScope -Force; Set-Alias -Name dir -Value Show-ColorDir -Scope Global -Option AllScope -Force }"#,
        );
        // Thêm -NoProfile để tránh nạp các script cá nhân/chậm/treo từ profile người dùng.
        cmd.args(["-NoLogo", "-NoProfile", "-NoExit", "-Command", &script]);
    } else if lower_shell.contains("bash") {
        cmd.args(["--norc", "--noprofile"]);
    } else if lower_shell.contains("zsh") {
        cmd.args(["--no-rcs", "--no-globalrcs"]);
    } else if lower_shell.contains("cmd.exe") || lower_shell == "cmd" {
        cmd.args(["/Q"]);
    }

    let safe_cwd = sanitize_pty_path_input(cwd);
    let valid_cwd = safe_cwd
        .as_deref()
        .filter(|d| Path::new(d).is_dir())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("USERPROFILE")
                .or_else(|| std::env::var_os("HOME"))
                .map(PathBuf::from)
                .filter(|p| p.is_dir())
        })
        .or_else(|| std::env::current_dir().ok());
    if let Some(dir) = valid_cwd {
        cmd.cwd(dir);
    }
    cmd.env("TERM", "xterm-256color");
    cmd
}

fn resolve_shell_candidates(shell: Option<&str>) -> Vec<String> {
    let mut candidates: Vec<String> = Vec::new();
    let mut push_unique = |s: String| {
        let trimmed = s.trim();
        if !trimmed.is_empty() && !candidates.iter().any(|c| c.eq_ignore_ascii_case(trimmed)) {
            candidates.push(trimmed.to_string());
        }
    };

    if let Some(requested) = sanitize_pty_path_input(shell) {
        let requested_path = Path::new(&requested);
        let skip_broken_alias = requested_path.is_absolute() && !is_runnable_shell(requested_path);
        let is_bare_name = !requested.contains('\\') && !requested.contains('/');
        let low = requested.to_ascii_lowercase();

        if !skip_broken_alias {
            #[cfg(target_os = "windows")]
            {
                if is_bare_name {
                    if let Some(resolved) = resolve_runnable_in_path(&requested) {
                        push_unique(resolved);
                    } else if low != "pwsh" && low != "pwsh.exe" {
                        push_unique(requested.clone());
                    }
                } else {
                    push_unique(requested.clone());
                }
            }
            #[cfg(not(target_os = "windows"))]
            {
                let _ = is_bare_name;
                push_unique(requested.clone());
            }
        }

        if low.contains("pwsh") || low.contains("powershell") || skip_broken_alias {
            push_unique(default_shell());
            push_unique(windows_powershell_fallback());
            #[cfg(target_os = "windows")]
            push_unique(windows_cmd_fallback());
        }
    } else {
        push_unique(default_shell());
        push_unique(windows_powershell_fallback());
        #[cfg(target_os = "windows")]
        push_unique(windows_cmd_fallback());
    }

    candidates
}

impl PtySession {
    pub fn spawn(
        shell: Option<String>,
        cwd: Option<String>,
        rows: u16,
        cols: u16,
        on_data: Channel<InvokeResponseBody>,
        flush_ms: u64,
    ) -> Result<Self> {
        let (rows, cols) = clamp_pty_dimensions(rows, cols);
        let pair = native_pty_system()
            .openpty(PtySize { rows, cols, pixel_width: 0, pixel_height: 0 })
            .map_err(|e| anyhow!("openpty: {e}"))?;

        let candidates = resolve_shell_candidates(shell.as_deref());

        let mut spawned_child: Option<Box<dyn Child + Send + Sync>> = None;
        let mut last_err: Option<anyhow::Error> = None;
        for candidate in &candidates {
            // Tránh gọi trực tiếp App Execution Alias 0-byte bị hỏng trên Windows
            let cand_path = Path::new(candidate);
            if cand_path.is_absolute() && !is_runnable_shell(cand_path) {
                continue;
            }
            let cmd = build_shell_command(candidate, cwd.as_deref());
            match pair.slave.spawn_command(cmd) {
                Ok(c) => {
                    spawned_child = Some(c);
                    break;
                }
                Err(e) => {
                    last_err = Some(anyhow!("spawn {candidate}: {e}"));
                }
            }
        }

        let Some(mut child) = spawned_child else {
            return Err(last_err.unwrap_or_else(|| anyhow!("no runnable shell found")));
        };

        // Gắn tiến trình shell vào Windows Job Object (KILL_ON_JOB_CLOSE) để dọn sạch
        // cả cây tiến trình cháu (dev server, AI agent CLI, python/node) khi đóng pane/app.
        let job = ProcessJob::new_kill_on_close().and_then(|j| {
            let assigned = child.process_id().is_some_and(|pid| j.assign_pid(pid));
            assigned.then_some(j)
        });

        // Bỏ slave để reader nhận EOF khi shell thoát.
        drop(pair.slave);

        let reader = match pair.master.try_clone_reader() {
            Ok(r) => r,
            Err(e) => {
                drop(job);
                let _ = child.kill();
                drop(pair.master);
                let _ = child.wait();
                return Err(anyhow!("reader: {e}"));
            }
        };
        let mut writer = match pair.master.take_writer() {
            Ok(w) => w,
            Err(e) => {
                drop(job);
                let _ = child.kill();
                drop(pair.master);
                let _ = child.wait();
                return Err(anyhow!("writer: {e}"));
            }
        };

        let alive = Arc::new(AtomicBool::new(true));

        // ── Luồng ghi stdin bất đồng bộ (Dedicated Background Writer Thread) ───
        // Tránh deadlock và không chặn luồng UI / IPC: dữ liệu ghi từ frontend được
        // đẩy vào sync_channel có trần dung lượng và ghi tuần tự vào ConPTY pipe ở background.
        let (tx_write, rx_write) = std::sync::mpsc::sync_channel::<Vec<u8>>(WRITE_QUEUE_CAP);
        let write_alive = alive.clone();
        std::thread::spawn(move || {
            while let Ok(data) = rx_write.recv() {
                if !write_alive.load(Ordering::Acquire) {
                    break;
                }
                if writer.write_all(&data).is_err() || writer.flush().is_err() {
                    break;
                }
            }
        });

        let inner = Arc::new(SessionInner {
            master: Mutex::new(Some(pair.master)),
            tx_write: Mutex::new(Some(tx_write)),
            process: Mutex::new(Some((child, job))),
            flow: Flow::new(),
            alive: alive.clone(),
        });

        // ── Pipeline đọc -> gom/giải mã biên UTF-8 -> gửi IPC (Strict FIFO) ──
        // Chỉ có MỘT luồng duy nhất gọi `ch.send(...)`, loại bỏ hoàn toàn lỗi đảo thứ tự
        // chunk, không cần mutex cho buffer output, không cắt ngang ký tự UTF-8 đa byte,
        // và ngủ hẳn trong kernel khi terminal rảnh (0 wakeups/giây).
        let (tx_out, rx_out) = std::sync::mpsc::sync_channel::<Vec<u8>>(PIPE_QUEUE_CAP);
        std::thread::spawn(move || pump_output(reader, tx_out, &alive));

        {
            let ch = on_data;
            let inner = Arc::clone(&inner);
            let flush_dur = Duration::from_millis(flush_ms.max(1));
            std::thread::spawn(move || {
                use std::sync::mpsc::RecvTimeoutError;

                let send_chunk = |out: Vec<u8>| -> bool {
                    inner.flow.acquire() && ch.send(InvokeResponseBody::Raw(out)).is_ok()
                };

                let mut splitter = Utf8StreamSplitter::with_capacity(READ_BUF);
                let mut stale_utf8_ticks: u8 = 0;

                while inner.alive.load(Ordering::Acquire) {
                    let next = if splitter.is_empty() {
                        rx_out.recv().map_err(|_| RecvTimeoutError::Disconnected)
                    } else {
                        rx_out.recv_timeout(flush_dur)
                    };

                    match next {
                        Ok(bytes) => {
                            stale_utf8_ticks = 0;
                            splitter.push(&bytes);
                            if splitter.len() >= READ_BUF {
                                if let Some(out) = splitter.take_safe() {
                                    if !send_chunk(out) {
                                        break;
                                    }
                                }
                            }
                        }
                        Err(RecvTimeoutError::Timeout) => {
                            if let Some(out) = splitter.take_safe() {
                                stale_utf8_ticks = 0;
                                if !send_chunk(out) {
                                    break;
                                }
                            } else if !splitter.is_empty() {
                                stale_utf8_ticks = stale_utf8_ticks.saturating_add(1);
                                if stale_utf8_ticks >= MAX_STALE_UTF8_TICKS {
                                    stale_utf8_ticks = 0;
                                    if let Some(out) = splitter.flush_all() {
                                        if !send_chunk(out) {
                                            break;
                                        }
                                    }
                                }
                            }
                        }
                        Err(RecvTimeoutError::Disconnected) => {
                            if let Some(out) = splitter.flush_all() {
                                let _ = send_chunk(out);
                            }
                            break;
                        }
                    }
                }
                // Unblock a full sync_channel before closing the master or waiting on the child.
                drop(rx_out);
                inner.shutdown(true);
                // Gửi frame 0-byte báo EOF tức thì cho frontend (thay thế vòng polling pty_alive 1Hz).
                let _ = ch.send(InvokeResponseBody::Raw(Vec::new()));
            });
        }

        Ok(PtySession { inner })
    }

    /// Gửi dữ liệu tới stdin của tiến trình con thông qua kênh có giới hạn (tránh phình RAM khi child treo).
    pub fn write(&self, data: &[u8]) -> Result<()> {
        if data.len() > MAX_PTY_WRITE_BYTES {
            return Err(anyhow!(
                "pty write payload exceeds limit ({} bytes)",
                MAX_PTY_WRITE_BYTES
            ));
        }
        let tx = self.inner.tx_write.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let Some(tx) = tx else {
            return Err(anyhow!("pty session is closed"));
        };
        tx.try_send(data.to_vec()).map_err(|e| anyhow!("{e}"))
    }

    pub fn resize(&self, rows: u16, cols: u16) -> Result<()> {
        let (rows, cols) = clamp_pty_dimensions(rows, cols);
        let master = self.inner.master.lock().unwrap_or_else(|e| e.into_inner());
        let Some(ref m) = *master else {
            return Err(anyhow!("pty session is closed"));
        };
        m.resize(PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        })
        .map_err(|e| anyhow!("resize: {e}"))
    }

    /// Frontend báo đã ghi xong `k` chunk vào xterm.
    pub fn ack(&self, k: usize) {
        self.inner.flow.release(k);
    }

    pub fn is_alive(&self) -> bool {
        self.inner.alive.load(Ordering::Acquire)
    }

    /// Dọn sạch session theo thứ tự an toàn (idempotent):
    /// 1) Ngắt cờ `alive` & đánh thức mọi `Condvar` đang chờ ACK (`flow.close()`).
    /// 2) Đóng kênh ghi stdin (`tx_write`) để luồng writer thoát ngay lập tức.
    /// 3) Kết thúc Windows Job Object (diệt toàn bộ cây tiến trình con) và `child.kill()`.
    /// 4) Đóng ConPTY `master` để luồng reader nhận EOF tức thì.
    /// 5) Thu gom exit status (`child.wait()`): đồng bộ khi thoát app (`wait_sync = true`),
    ///    hoặc trên background thread khi chỉ đóng một pane để không khựng UI/IPC.
    pub fn shutdown(&self, wait_sync: bool) {
        self.inner.shutdown(wait_sync);
    }
}

impl Drop for PtySession {
    /// Đảm bảo đóng panel hay hủy manager không bao giờ bỏ lại `pwsh.exe` mồ côi (tiêu chí B4).
    fn drop(&mut self) {
        self.shutdown(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_default_shell_is_runnable() {
        let shell = default_shell();
        assert!(!shell.is_empty());
        let p = Path::new(&shell);
        if p.is_absolute() {
            assert!(is_runnable_shell(p), "default_shell returned non-runnable path: {shell}");
        }
    }

    #[test]
    fn test_resolve_shell_candidates_skips_broken_pwsh_alias() {
        let candidates = resolve_shell_candidates(Some("pwsh.exe"));
        assert!(!candidates.is_empty(), "fallback candidates must not be empty");
        assert!(
            candidates.iter().any(|c| c.eq_ignore_ascii_case(&default_shell())),
            "candidates should include default_shell fallback: {candidates:?}"
        );
        #[cfg(target_os = "windows")]
        if let Some(local_app) = std::env::var_os("LOCALAPPDATA") {
            let alias = PathBuf::from(local_app)
                .join("Microsoft")
                .join("WindowsApps")
                .join("pwsh.exe");
            if alias.exists() && !is_runnable_shell(&alias) {
                assert!(
                    !candidates.iter().any(|c| c.eq_ignore_ascii_case("pwsh.exe")),
                    "broken bare pwsh.exe alias should not be tried ahead of fallback: {candidates:?}"
                );
                let alias_str = alias.to_string_lossy().into_owned();
                let abs_candidates = resolve_shell_candidates(Some(&alias_str));
                assert!(
                    !abs_candidates.iter().any(|c| c.eq_ignore_ascii_case(&alias_str)),
                    "broken absolute pwsh.exe alias should be skipped: {abs_candidates:?}"
                );
            }
        }
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn test_conpty_spawns_and_echoes() {
        let shell = default_shell();
        let pair = native_pty_system()
            .openpty(PtySize { rows: 24, cols: 80, pixel_width: 0, pixel_height: 0 })
            .expect("openpty failed");
        let cmd = build_shell_command(&shell, None);
        let mut child = pair.slave.spawn_command(cmd).expect("spawn_command failed");
        drop(pair.slave);

        let mut reader = pair.master.try_clone_reader().expect("reader");
        let mut writer = pair.master.take_writer().expect("writer");
        let (tx, rx) = std::sync::mpsc::channel::<Vec<u8>>();
        std::thread::spawn(move || {
            let mut buf = [0u8; 4096];
            while let Ok(n) = reader.read(&mut buf) {
                if n == 0 {
                    break;
                }
                if tx.send(buf[..n].to_vec()).is_err() {
                    break;
                }
            }
        });

        // Respond to ConPTY initial ESC[6n cursor query just like xterm.js does
        std::thread::sleep(Duration::from_millis(150));
        let _ = writer.write_all(b"\x1b[1;1R");
        let _ = writer.flush();
        std::thread::sleep(Duration::from_millis(300));
        let _ = writer.write_all(b"echo BINBOX_PTY_OK\r");
        let _ = writer.flush();

        let deadline = std::time::Instant::now() + Duration::from_secs(6);
        let mut collected = String::new();
        while std::time::Instant::now() < deadline {
            if let Ok(chunk) = rx.recv_timeout(Duration::from_millis(200)) {
                collected.push_str(&String::from_utf8_lossy(&chunk));
                if collected.contains("BINBOX_PTY_OK") && collected.contains("133;A") {
                    break;
                }
            }
        }
        let _ = child.kill();
        let _ = child.wait();
        assert!(collected.contains("BINBOX_PTY_OK"), "Did not observe shell echo! Output: {collected}");
    }

    #[test]
    fn test_flow_close_wakes_blocked_waiter_immediately() {
        let flow = Arc::new(Flow::new());
        for _ in 0..MAX_IN_FLIGHT {
            assert!(flow.acquire());
        }

        let waiter_flow = Arc::clone(&flow);
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || tx.send(waiter_flow.acquire()).unwrap());
        assert!(rx.recv_timeout(Duration::from_millis(20)).is_err());
        flow.close();
        assert!(!rx.recv_timeout(Duration::from_secs(2)).expect("blocked on shutdown"));
        flow.release(MAX_IN_FLIGHT);
        assert!(!flow.acquire(), "late ACK must not reopen flow");
    }

    #[test]
    fn close_with_full_output_queue_drains_remaining_pipe_bytes() {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let (done, result) = std::sync::mpsc::channel();
        let alive = Arc::new(AtomicBool::new(true));
        let reader_alive = alive.clone();
        std::thread::spawn(move || {
            let mut input = std::io::Cursor::new(vec![42; READ_BUF * 8]);
            pump_output(&mut input, tx, &reader_alive);
            done.send(input.position()).unwrap();
        });
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap().len(), READ_BUF);
        alive.store(false, Ordering::Release);
        drop(rx);
        assert_eq!(result.recv_timeout(Duration::from_secs(2)).unwrap(), (READ_BUF * 8) as u64);
    }

    #[test]
    fn test_utf8_stream_splitter_handles_vietnamese_and_emoji_chunks() {
        let sample = "Chào BinBox ệ ữ 🚀✨\x1b[36mOK\x1b[0m";
        let bytes = sample.as_bytes();
        let mut splitter = Utf8StreamSplitter::with_capacity(32);
        let mut out = Vec::new();
        for piece in bytes.chunks(2) {
            splitter.push(piece);
            if let Some(ready) = splitter.take_safe() {
                assert!(std::str::from_utf8(&ready).is_ok());
                out.extend_from_slice(&ready);
            }
        }
        if let Some(tail) = splitter.flush_all() {
            out.extend_from_slice(&tail);
        }
        assert_eq!(String::from_utf8(out).unwrap(), sample);
    }
}
