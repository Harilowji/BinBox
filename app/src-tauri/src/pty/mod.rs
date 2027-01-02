pub mod session;

use anyhow::{anyhow, Result};
use session::{PtySession, SessionId};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use tauri::ipc::{Channel, InvokeResponseBody};

const MAX_PTY_SESSIONS: usize = 64;

/// Nhiều session cùng lúc ngay từ đầu — phase 04 sẽ có nhiều panel,
/// và đổi từ một-session sang nhiều-session sau đó thì phải viết lại nửa module.
#[derive(Default)]
pub struct PtyManager {
    next_id: AtomicU32,
    sessions: Mutex<HashMap<SessionId, Arc<PtySession>>>,
}

impl PtyManager {
    fn get_session(&self, id: SessionId) -> Result<Arc<PtySession>> {
        let map = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        map.get(&id)
            .cloned()
            .ok_or_else(|| anyhow!("session {id} does not exist"))
    }

    pub fn spawn(
        &self,
        shell: Option<String>,
        cwd: Option<String>,
        rows: u16,
        cols: u16,
        on_data: Channel<InvokeResponseBody>,
        flush_ms: u64,
    ) -> Result<SessionId> {
        {
            let map = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
            if map.len() >= MAX_PTY_SESSIONS {
                return Err(anyhow!(
                    "maximum active PTY session limit ({MAX_PTY_SESSIONS}) reached"
                ));
            }
        }
        let s = Arc::new(PtySession::spawn(shell, cwd, rows, cols, on_data, flush_ms)?);
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let mut map = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        if map.len() >= MAX_PTY_SESSIONS {
            drop(map);
            s.shutdown(true);
            return Err(anyhow!(
                "maximum active PTY session limit ({MAX_PTY_SESSIONS}) reached"
            ));
        }
        map.insert(id, s);
        Ok(id)
    }

    pub fn write(&self, id: SessionId, data: &[u8]) -> Result<()> {
        let session = self.get_session(id)?;
        session.write(data)
    }

    pub fn resize(&self, id: SessionId, rows: u16, cols: u16) -> Result<()> {
        // Giải phóng khóa `sessions` trước khi gọi ConPTY `ResizePseudoConsole` chặn I/O.
        let session = self.get_session(id)?;
        session.resize(rows, cols)
    }

    pub fn ack(&self, id: SessionId, k: usize) {
        // Ack tới session đã đóng là chuyện bình thường (chunk cuối về sau khi kill).
        let session = {
            let map = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
            map.get(&id).cloned()
        };
        if let Some(s) = session {
            s.ack(k);
        }
    }

    pub fn is_alive(&self, id: SessionId) -> bool {
        let session = {
            let map = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
            map.get(&id).cloned()
        };
        session.map(|s| s.is_alive()).unwrap_or(false)
    }

    /// Tách session ra khỏi map trước rồi mới shutdown/drop ngoài phạm vi khóa.
    pub fn kill(&self, id: SessionId) {
        let session = {
            let mut map = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
            map.remove(&id)
        };
        if let Some(s) = session {
            s.shutdown(false);
        }
    }

    pub fn kill_all(&self) {
        let drained: Vec<Arc<PtySession>> = {
            let mut map = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
            map.drain().map(|(_, s)| s).collect()
        };
        for s in drained {
            s.shutdown(false);
        }
    }

    /// Dùng khi đóng cửa sổ chính / thoát ứng dụng: kết thúc Job Object và chờ tiến trình con
    /// thoát hẳn đồng bộ trước khi tiến trình BinBox kết thúc để không sót zombie process.
    pub fn kill_all_sync(&self) {
        let drained: Vec<Arc<PtySession>> = {
            let mut map = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
            map.drain().map(|(_, s)| s).collect()
        };
        for s in drained {
            s.shutdown(true);
        }
    }
}
