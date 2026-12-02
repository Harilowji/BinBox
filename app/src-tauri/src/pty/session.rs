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

/// Hạn chờ ACK giảm xuống 150ms để không bao giờ treo khựng terminal nếu frontend trễ ACK.
const ACK_TIMEOUT: Duration = Duration::from_millis(150);

const READ_BUF: usize = 1 << 16;

/// Cửa sổ trượt: chặn ngay tại thread đọc PTY.
/// Chặn ở đây là **có chủ ý** — nó lan ngược qua ConPTY tới chính shell,
/// nên tiến trình đang xả output sẽ bị ghì lại thay vì để ta nuốt không kịp.
struct Flow {
    n: Mutex<usize>,
    cv: Condvar,
}

impl Flow {
    fn new() -> Self {
        Flow { n: Mutex::new(0), cv: Condvar::new() }
    }

    fn acquire(&self, chunk_len: usize) {
        // Các chunk nhỏ như phím gõ / prompt echo (< 512 bytes) không bao giờ bị nghẽn backpressure
        if chunk_len < 512 {
            return;
        }
        let mut n = self.n.lock().unwrap();
        while *n >= MAX_IN_FLIGHT {
            let (guard, timeout) = self.cv.wait_timeout(n, ACK_TIMEOUT).unwrap();
            n = guard;
            if timeout.timed_out() {
                // Thoát nghẽn dây chuyền: nếu quá hạn ACK (do webview bận render/GC),
                // giải tỏa một nửa hạn mức để luồng dữ liệu tiếp tục mà không khựng thêm.
                *n = MAX_IN_FLIGHT / 2;
                break;
            }
        }
        *n += 1;
    }

    fn release(&self, k: usize) {
        let mut n = self.n.lock().unwrap();
        *n = n.saturating_sub(k);
        self.cv.notify_all();
    }
}

pub struct PtySession {
    master: Box<dyn MasterPty + Send>,
    tx_write: std::sync::mpsc::Sender<Vec<u8>>,
    child: Arc<Mutex<Option<Box<dyn Child + Send + Sync>>>>,
    flow: Arc<Flow>,
    alive: Arc<AtomicBool>,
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
            r#"[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; [Console]::InputEncoding = [System.Text.Encoding]::UTF8; $OutputEncoding = [System.Text.Encoding]::UTF8; $global:__prompt_orig = $function:prompt; function prompt { $exit = $LASTEXITCODE; $e = [char]27; $cwd = $executionContext.SessionState.Path.CurrentLocation.Path; [Console]::Write("$e]133;D;$exit`a$e]7;file:///$($cwd.Replace([char]92,'/'))`a$e]133;A`a"); $p = if ($global:__prompt_orig) { & $global:__prompt_orig } else { "PS $($executionContext.SessionState.Path.CurrentLocation)> " }; [Console]::Write("$e]133;B`a"); return $p }; try { Set-PSReadLineKeyHandler -Chord Enter -ScriptBlock { $l = $null; $c = $null; [Microsoft.PowerShell.PSConsoleReadLine]::GetBufferState([ref]$l, [ref]$c); [Microsoft.PowerShell.PSConsoleReadLine]::AcceptLine(); if ($l -and $l.Trim()) { $errs = $null; [void][System.Management.Automation.Language.Parser]::ParseInput($l, [ref]$null, [ref]$errs); if (-not ($errs | Where-Object { $_.IncompleteInput })) { $e = [char]27; $one = $l.Replace([char]13, ' ').Replace([char]10, ' '); [Console]::Write("$e]133;C;$one`a") } } } } catch {}"#,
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

    let valid_cwd = cwd
        .filter(|d| !d.trim().is_empty() && Path::new(d).is_dir())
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

    if let Some(requested) = shell.map(str::trim).filter(|s| !s.is_empty()) {
        let requested_path = Path::new(requested);
        let skip_broken_alias = requested_path.is_absolute() && !is_runnable_shell(requested_path);
        let is_bare_name = !requested.contains('\\') && !requested.contains('/');
        let low = requested.to_ascii_lowercase();

        if !skip_broken_alias {
            #[cfg(target_os = "windows")]
            {
                if is_bare_name {
                    if let Some(resolved) = resolve_runnable_in_path(requested) {
                        push_unique(resolved);
                    } else if low != "pwsh" && low != "pwsh.exe" {
                        push_unique(requested.to_string());
                    }
                } else {
                    push_unique(requested.to_string());
                }
            }
            #[cfg(not(target_os = "windows"))]
            {
                let _ = is_bare_name;
                push_unique(requested.to_string());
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
        let rows = rows.max(1);
        let cols = cols.max(1);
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

        let child = match spawned_child {
            Some(c) => c,
            None => return Err(last_err.unwrap_or_else(|| anyhow!("no runnable shell found"))),
        };
        // Bỏ slave để reader nhận EOF khi shell thoát.
        drop(pair.slave);

        let mut reader = pair.master.try_clone_reader().map_err(|e| anyhow!("reader: {e}"))?;
        let mut writer = pair.master.take_writer().map_err(|e| anyhow!("writer: {e}"))?;

        let flow = Arc::new(Flow::new());
        let alive = Arc::new(AtomicBool::new(true));
        let buf = Arc::new(Mutex::new(Vec::<u8>::with_capacity(READ_BUF)));

        // ── Luồng ghi stdin bất đồng bộ (Dedicated Background Writer Thread) ───
        // Tránh deadlock và không chặn luồng UI / IPC: dữ liệu ghi từ frontend được
        // đẩy vào mpsc channel và ghi tuần tự vào ConPTY pipe ở background.
        let (tx_write, rx_write) = std::sync::mpsc::channel::<Vec<u8>>();
        let write_alive = alive.clone();
        std::thread::spawn(move || {
            while let Ok(data) = rx_write.recv() {
                if !write_alive.load(Ordering::Relaxed) {
                    break;
                }
                if writer.write_all(&data).is_err() || writer.flush().is_err() {
                    break;
                }
            }
        });

        // ── thread đọc ───────────────────────────────────────────────────────
        // Chỉ gom. Ngưỡng gom đặt trên 16 KB mới có tác dụng: ConPTY trả dữ liệu
        // theo đợt ~16 KB nên mọi ngưỡng nhỏ hơn bị vượt ngay lập tức (A7).
        {
            let buf = buf.clone();
            let ch = on_data.clone();
            let alive = alive.clone();
            let flow = flow.clone();
            std::thread::spawn(move || {
                let mut chunk = vec![0u8; READ_BUF];
                loop {
                    match reader.read(&mut chunk) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            let out = {
                                let mut b = buf.lock().unwrap();
                                b.extend_from_slice(&chunk[..n]);
                                if b.len() >= READ_BUF {
                                    Some(std::mem::replace(&mut *b, Vec::with_capacity(READ_BUF)))
                                } else {
                                    None
                                }
                            };
                            if let Some(out) = out {
                                flow.acquire(out.len());
                                if ch.send(InvokeResponseBody::Raw(out)).is_err() {
                                    break;
                                }
                            }
                        }
                    }
                }
                alive.store(false, Ordering::Relaxed);
            });
        }

        // ── thread hẹn giờ ───────────────────────────────────────────────────
        // Tách riêng vì `read()` là blocking: gộp chung một vòng lặp thì phần dư
        // sẽ nằm chờ tới khi có byte mới, tức prompt hiện chậm.
        {
            let buf = buf.clone();
            let ch = on_data.clone();
            let alive = alive.clone();
            let flow = flow.clone();
            std::thread::spawn(move || {
                while alive.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(flush_ms.max(1)));
                    let out = {
                        let mut b = buf.lock().unwrap();
                        if b.is_empty() {
                            None
                        } else {
                            Some(std::mem::replace(&mut *b, Vec::with_capacity(READ_BUF)))
                        }
                    };
                    if let Some(out) = out {
                        flow.acquire(out.len());
                        if ch.send(InvokeResponseBody::Raw(out)).is_err() {
                            break;
                        }
                    }
                }
            });
        }

        let child = Arc::new(Mutex::new(Some(child)));
        Ok(PtySession { master: pair.master, tx_write, child, flow, alive })
    }

    /// Gửi dữ liệu tới stdin của tiến trình con thông qua kênh không chặn (non-blocking).
    pub fn write(&self, data: &[u8]) -> Result<()> {
        self.tx_write.send(data.to_vec()).map_err(|e| anyhow!("{e}"))
    }

    pub fn resize(&self, rows: u16, cols: u16) -> Result<()> {
        self.master
            .resize(PtySize {
                rows: rows.max(1),
                cols: cols.max(1),
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|e| anyhow!("resize: {e}"))
    }

    /// Frontend báo đã ghi xong `k` chunk vào xterm.
    pub fn ack(&self, k: usize) {
        self.flow.release(k);
    }

    pub fn is_alive(&self) -> bool {
        self.alive.load(Ordering::Relaxed)
    }

}

impl Drop for PtySession {
    /// Không có cái này thì đóng panel sẽ để lại `pwsh.exe` mồ côi (tiêu chí B4).
    /// Đưa việc chờ child process sang background thread để không bao giờ chặn UI/IPC thread.
    fn drop(&mut self) {
        self.alive.store(false, Ordering::Relaxed);
        let child_arc = self.child.clone();
        std::thread::spawn(move || {
            if let Ok(mut lock) = child_arc.lock() {
                if let Some(mut child) = lock.take() {
                    let _ = child.kill();
                    let _ = child.wait();
                }
            }
        });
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
}
