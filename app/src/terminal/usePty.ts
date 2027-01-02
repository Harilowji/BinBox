import { useCallback, useEffect, useRef, useState } from "react";
import { invoke, Channel } from "@tauri-apps/api/core";
import { Terminal } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import { WebglAddon } from "@xterm/addon-webgl";
import { Unicode11Addon } from "@xterm/addon-unicode11";
import type { ITheme } from "@xterm/xterm";
import { registerFileLinkProvider } from "./links";
import { Osc133Tracker, type CommandBlock } from "./osc133";
import { useSessions } from "../store/sessions";
import { notifyTerminalTyping } from "../dock/dockState";
import {
  handleTerminalAgyImagePaste,
  handleTerminalFallbackImagePaste,
  handleTerminalPasteShortcut,
  writeClipboardText,
} from "./clipboard";

export type PtyState = "starting" | "running" | "exited" | "error";

const HIDDEN_WEBGL_RELEASE_MS = 700;
const MAX_QUEUED_COMMANDS_PER_PANEL = 20;
const mountedPtyPanels = new Set<string>();
const queuedPanelCommands = new Map<string, string[]>();

if (typeof window !== "undefined") {
  window.addEventListener("binbox:run-command", (e: Event) => {
    const custom = e as CustomEvent<{ cmd: string; panelKey?: string }>;
    const key = custom.detail?.panelKey;
    const cmd = custom.detail?.cmd;
    if (!key || !cmd || mountedPtyPanels.has(key)) return;
    const existing = queuedPanelCommands.get(key) ?? [];
    if (existing.length < MAX_QUEUED_COMMANDS_PER_PANEL) {
      existing.push(cmd);
      queuedPanelCommands.set(key, existing);
    }
    e.preventDefault();
  });
}
const IMAGE_PROTOCOL_MARKERS = [
  new Uint8Array([0x1b, 0x50, 0x71]), // SIXEL: ESC P q
  new Uint8Array([0x1b, 0x5d, 0x31, 0x33, 0x33, 0x37, 0x3b, 0x46, 0x69, 0x6c, 0x65, 0x3d]),
];

/** Nhận diện SIXEL/iTerm image kể cả khi escape sequence bị cắt giữa hai PTY chunk. */
function containsImageProtocol(data: Uint8Array, states: number[]): boolean {
  for (const byte of data) {
    for (let index = 0; index < IMAGE_PROTOCOL_MARKERS.length; index += 1) {
      const marker = IMAGE_PROTOCOL_MARKERS[index];
      let state = states[index];
      if (byte === marker[state]) state += 1;
      else state = byte === marker[0] ? 1 : 0;

      if (state === marker.length) {
        states[index] = 0;
        return true;
      }
      states[index] = state;
    }
  }
  return false;
}

export type PtyOptions = {
  shell?: string;
  cwd?: string;
  /** Font terminal — chốt theo font thật có trên máy, không phải font tưởng tượng. */
  fontFamily?: string;
  fontSize?: number;
  cursorStyle?: "block" | "underline" | "bar";
  /** Bảng màu sinh từ ảnh nền (phase 03). Đổi lúc đang chạy được. */
  theme?: ITheme;
  /** Khoá panel — chỉ dùng để biết có nên giành focus lúc mở hay không. */
  panelKey?: string;
  /** Panel ở workspace đang nhìn thấy. Panel ẩn không cần ping backend mỗi giây. */
  panelVisible?: boolean;
  /** Số dòng output giữ trong buffer của xterm. */
  scrollback?: number;
};

const normalizeScrollback = (value?: number) =>
  Math.max(1000, Math.min(20000, Math.round(value ?? 5000)));

/**
 * Nối một `Terminal` của xterm.js với một PTY ở Rust.
 *
 * Điểm khác spike: **có ack**. Rust chỉ cho tối đa 16 chunk bay cùng lúc và chờ
 * frontend báo đã ghi xong. Không có nó, đổ 47,7 MB làm RAM đỉnh lên ~750 MB.
 */
export function usePty(host: React.RefObject<HTMLDivElement | null>, opts: PtyOptions = {}) {
  const [sessionId, setSessionId] = useState<number | null>(null);
  const [state, setState] = useState<PtyState>("starting");
  const [error, setError] = useState("");
  const [blocks, setBlocks] = useState<CommandBlock[]>([]);
  /** Dòng lệnh đang chạy theo OSC 133 C/D. */
  const [running, setRunning] = useState<string | null>(null);
  /** Thư mục shell đang đứng, theo OSC 7. Đổi theo mỗi lần `cd`. */
  const [cwd, setCwd] = useState<string | undefined>(opts.cwd);
  const cwdRef = useRef<string | undefined>(opts.cwd);
  const panelKeyRef = useRef(opts.panelKey);
  panelKeyRef.current = opts.panelKey;
  const panelVisibleRef = useRef(opts.panelVisible !== false);
  const flushRef = useRef<() => void>(() => {});
  const sendBytesRef = useRef<(bytes: number[]) => void>(() => {});
  const refitRef = useRef<() => void>(() => {});
  const termRef = useRef<Terminal | null>(null);
  const trackerRef = useRef<Osc133Tracker | null>(null);
  const webglRef = useRef<WebglAddon | null>(null);
  const visibilityHandlerRef = useRef<(visible: boolean) => void>(() => undefined);

  useEffect(() => {
    // Không đặt guard "đã mount rồi thì thôi": StrictMode chạy mount → cleanup →
    // mount lại, guard sẽ chặn lần hai và để lại terminal đã bị dispose.
    // Cleanup dưới đây dọn đủ nên chạy lại là an toàn.
    if (!host.current) return;

    const term = new Terminal({
      allowProposedApi: true,
      // Bắt buộc để nền terminal ăn được alpha (thấy ảnh nền phía sau). xterm chốt cờ này
      // lúc `open()` và không đổi lại được, nên bật sẵn — kéo thanh trong suốt lúc đang
      // chạy vẫn ăn ngay, khỏi phải mở lại panel.
      allowTransparency: true,
      fontFamily:
        opts.fontFamily ??
        '"CaskaydiaCove Nerd Font","Cascadia Mono",Consolas,monospace',
      fontSize: opts.fontSize ?? 13,
      lineHeight: 1.2,
      letterSpacing: 0,
      cursorBlink: true,
      cursorStyle: opts.cursorStyle ?? "block",
      scrollback: normalizeScrollback(opts.scrollback),
      // Cả 16 màu ANSI đều sinh từ ảnh nền, chroma đã nhân 1,7 lần so với chrome (U3).
      theme: opts.theme,
    });

    const fit = new FitAddon();
    term.loadAddon(fit);
    // Unicode 11 để chữ rộng (CJK, emoji) không lệch cột — tiêu chí B5.
    const uni = new Unicode11Addon();
    term.loadAddon(uni);
    term.unicode.activeVersion = "11";
    term.open(host.current);
    let id: number | null = null;
    let disposed = false;
    let webglReleaseTimer: ReturnType<typeof setTimeout> | null = null;
    let webglRefreshTimer: ReturnType<typeof setTimeout> | null = null;
    let initialFitFrame: number | null = null;
    let flushFrame: number | null = null;
    let flushTimer: ReturnType<typeof setTimeout> | null = null;
    const attachWebgl = () => {
      if (disposed || webglRef.current) return;
      try {
        const gl = new WebglAddon();
        gl.onContextLoss(() => {
          if (webglRef.current === gl) webglRef.current = null;
          try { gl.dispose(); } catch {}
          if (disposed) return;
          // Tự động khôi phục render canvas thông thường khi mất ngữ cảnh GPU
          if (webglRefreshTimer) clearTimeout(webglRefreshTimer);
          webglRefreshTimer = setTimeout(() => {
            webglRefreshTimer = null;
            if (disposed) return;
            try {
              term.refresh(0, Math.max(0, term.rows - 1));
            } catch {}
          }, 60);
        });
        term.loadAddon(gl);
        webglRef.current = gl;
      } catch {
        // Không có WebGL thì xterm tự dùng canvas renderer — chậm hơn, vẫn chạy.
      }
    };
    // Workspace khởi động ở trạng thái ẩn dùng renderer mặc định cho tới lần đầu xuất hiện,
    // tránh tạo rồi huỷ texture ngay trong 700 ms đầu của phiên.
    if (panelVisibleRef.current) attachWebgl();
    try {
      fit.fit();
    } catch {}
    initialFitFrame = requestAnimationFrame(() => {
      initialFitFrame = null;
      if (disposed) return;
      try { fit.fit(); } catch {}
    });
    termRef.current = term;
    // Móc để bài kiểm tự động đọc được trạng thái thật của xterm (`hasSelection`, buffer…).
    // Không có nó thì mọi phép đo về terminal đều phải suy ra từ pixel hoặc từ DOM, và
    // những thứ như "có đang bôi đen không" thì WebGL renderer chẳng để lại dấu vết nào.
    (host.current as unknown as { __term?: Terminal }).__term = term;

    // Hàng đợi cho những gì phải gửi xuống Rust trước khi biết `sessionId`.
    //
    // Đây không phải tối ưu vặt, mà là chỗ sửa một bug làm chết hẳn terminal:
    // ConPTY được mở với cờ `PSUEDOCONSOLE_INHERIT_CURSOR`, nên việc đầu tiên nó làm là
    // gửi `ESC[6n` (Device Status Report) và **chặn tiến trình con** cho tới khi terminal
    // trả lời vị trí con trỏ. Bản trước gắn `term.onData` bên trong `.then()` của
    // `pty_spawn`; 4 byte đó thường về trước khi promise resolve, xterm sinh câu trả lời
    // khi chưa có ai nghe, và câu trả lời rơi mất. Shell nằm im vĩnh viễn ở bước nối
    // console — nhìn ra ngoài là "panel trống, không có prompt", `pty_alive` vẫn báo sống.
    // Mở nhiều panel một lúc (khôi phục layout đã lưu) thì mọi panel trừ cái cuối đều dính.
    const pendingIn: number[] = [];
    let pendingAcks = 0;
    let flushScheduled = false;

    const flush = () => {
      flushScheduled = false;
      if (flushFrame !== null) {
        cancelAnimationFrame(flushFrame);
        flushFrame = null;
      }
      if (flushTimer !== null) {
        clearTimeout(flushTimer);
        flushTimer = null;
      }
      if (disposed || id === null) return;
      // Output acknowledgements and queued input (including ConPTY's initial ESC[6n cursor
      // reply and queued run-command payloads) must never stall when a panel is hidden.
      if (pendingIn.length > 0) {
        const data = pendingIn.splice(0, pendingIn.length);
        invoke("pty_write", { sessionId: id, data }).catch(() => {});
      }
      if (pendingAcks > 0) {
        const count = pendingAcks;
        pendingAcks = 0;
        invoke("pty_ack", { sessionId: id, count }).catch(() => {});
      }
    };
    flushRef.current = flush;

    const sendBytes = (bytes: number[]) => {
      if (disposed || bytes.length === 0) return;
      notifyTerminalTyping();
      for (let i = 0; i < bytes.length; i++) pendingIn.push(bytes[i]);
      flush();
    };
    sendBytesRef.current = sendBytes;

    // Batch các ACK output qua compositor frame để không làm nghẽn vòng lặp IPC của WebView2,
    // đồng thời giữ việc xả ngay lập tức cho các tương tác gõ phím của người dùng.
    const scheduleFlush = () => {
      if (disposed || flushScheduled) return;
      flushScheduled = true;
      if (panelVisibleRef.current && typeof requestAnimationFrame === "function") {
        flushFrame = requestAnimationFrame(() => {
          flushFrame = null;
          flush();
        });
      }
      // Luôn có timeout dự phòng nếu cửa sổ bị thu nhỏ (requestAnimationFrame bị trình duyệt tạm dừng)
      flushTimer = setTimeout(() => {
        flushTimer = null;
        if (flushScheduled) flush();
      }, 20);
    };

    // Gắn TRƯỚC khi spawn. Xem chú thích trên.
    term.onData((d) => {
      notifyTerminalTyping();
      const bytes = new TextEncoder().encode(d);
      for (let i = 0; i < bytes.length; i++) pendingIn.push(bytes[i]);
      flush();
    });

    // Phần lớn terminal chỉ in text. Chỉ tải/khởi tạo image addon khi PTY thật sự phát
    // SIXEL hoặc iTerm image, nhưng vẫn xếp hàng đúng thứ tự chunk trong lúc addon tải.
    const imageProtocolStates = IMAGE_PROTOCOL_MARKERS.map(() => 0);
    let imageAddonPromise: Promise<void> | null = null;
    let imageAddonPending = false;
    let outputChain = Promise.resolve();
    let chainPendingCount = 0;
    const writeOutput = (data: Uint8Array) => new Promise<void>((resolve) => {
      if (disposed) {
        resolve();
        return;
      }
      term.write(data, () => {
        pendingAcks += 1;
        scheduleFlush();
        resolve();
      });
    });

    const cols = term.cols > 0 ? term.cols : 80;
    const rows = term.rows > 0 ? term.rows : 24;
    let lastSentCols = cols;
    let lastSentRows = rows;

    let queuedDrainTimer: ReturnType<typeof setTimeout> | null = null;
    const encodeRunCommand = (cmd: string): Uint8Array => {
      const normalized = cmd.replace(/\r\n/g, "\n").trim();
      // Lệnh nhiều dòng dùng bracketed paste để PSReadLine nhận sạch trước khi thực thi.
      const payload = normalized.includes("\n")
        ? `\x1b[200~${normalized}\x1b[201~\r`
        : `${normalized}\r`;
      return new TextEncoder().encode(payload);
    };

    const drainQueuedCommands = () => {
      const key = panelKeyRef.current;
      if (!key || disposed || id === null) return;
      const queued = queuedPanelCommands.get(key);
      if (!queued || queued.length === 0) return;
      queuedPanelCommands.delete(key);
      for (const cmd of queued) {
        const cmdBytes = encodeRunCommand(cmd);
        for (let i = 0; i < cmdBytes.length; i++) pendingIn.push(cmdBytes[i]);
      }
      flush();
    };

    // Outside Tauri (e.g. Vite browser preview), `@tauri-apps/api/core`'s `Channel` throws
    // synchronously in its constructor because `__TAURI_INTERNALS__` is absent. Guard here so
    // opening a Terminal tile never crashes the React tree.
    if (typeof window === "undefined" || !("__TAURI_INTERNALS__" in window)) {
      setError("Desktop PTY bridge unavailable in browser preview");
      setState("error");
      term.writeln("\x1b[36mBinBox Terminal — Browser Preview Mode\x1b[0m");
      term.writeln("Native ConPTY shell requires the Tauri desktop runtime.");
    } else {
      const channel = new Channel<ArrayBuffer>();
      channel.onmessage = (buf) => {
        const data = new Uint8Array(buf);
        // Frame 0-byte từ Rust báo EOF tức thì khi shell kết thúc (thay thế poll 1Hz).
        if (data.byteLength === 0) {
          if (!disposed) setState("exited");
          return;
        }
        if (!imageAddonPromise && containsImageProtocol(data, imageProtocolStates)) {
          imageAddonPending = true;
          imageAddonPromise = import("@xterm/addon-image")
            .then(({ ImageAddon }) => {
              if (disposed) return;
              term.loadAddon(new ImageAddon({
                pixelLimit: 4_194_304,
                storageLimit: 32,
                sixelSizeLimit: 8_000_000,
                iipSizeLimit: 8_000_000,
              }));
            })
            .catch(() => {
              // Text output remains available when inline-image support cannot be loaded.
            })
            .finally(() => {
              imageAddonPending = false;
            });
        }

        if (imageAddonPending || chainPendingCount > 0) {
          // Chỉ giữ hàng đợi tuần tự trong lúc addon đang nạp hoặc chuỗi chờ còn chunk;
          // khi addon đã xong và chuỗi rỗng thì quay về đường ghi trực tiếp (0 Promise/chunk).
          chainPendingCount += 1;
          outputChain = outputChain
            .then(() => imageAddonPromise)
            .then(() => writeOutput(data))
            .finally(() => {
              chainPendingCount = Math.max(0, chainPendingCount - 1);
            });
        } else {
          void writeOutput(data);
        }
      };

      invoke<number>("pty_spawn", {
        shell: opts.shell ?? null,
        cwd: opts.cwd ?? null,
        rows,
        cols,
        onData: channel,
      })
        .then((newId) => {
          if (disposed) {
            invoke("pty_kill", { sessionId: newId }).catch(() => {});
            return;
          }
          id = newId;
          setSessionId(newId);
          setState("running");
          flush();
          // Đồng bộ lại kích thước nếu container đã fit khác trước lúc `pty_spawn` resolve.
          if (term.rows > 0 && term.cols > 0 && (term.rows !== lastSentRows || term.cols !== lastSentCols)) {
            lastSentRows = term.rows;
            lastSentCols = term.cols;
            invoke("pty_resize", { sessionId: newId, rows: term.rows, cols: term.cols }).catch(() => {});
          }
          // Đợi prompt PowerShell khởi tạo xong trước khi xả lệnh đang chờ (fallback 650ms).
          if (panelKeyRef.current && queuedPanelCommands.has(panelKeyRef.current)) {
            queuedDrainTimer = setTimeout(() => {
              queuedDrainTimer = null;
              drainQueuedCommands();
            }, 650);
          }
          // Chỉ panel đang được chọn mới giành con trỏ, nếu không panel mount sau cùng
          // sẽ cướp focus của panel user vừa bấm vào.
          if (!opts.panelKey || useSessions.getState().focused === opts.panelKey) term.focus();
        })
        .catch((e) => {
          if (disposed) return;
          const msg = String(e);
          setError(msg);
          setState("error");
          term.writeln(`\r\n\x1b[31m[Terminal spawn error]\x1b[0m ${msg}`);
        });
    }

    // `fit()` chạy ngay mỗi khung hình để canvas không bị co giãn méo, nhưng `pty_resize`
    // hoãn 90ms và bỏ qua nếu số hàng/cột không đổi — tránh ép ConPTY/TUI vẽ lại liên tục
    // và nhảy scroll khi đang kéo thanh chia.
    let resizeTimer: number | null = null;
    let resizeFrame: number | null = null;
    const fitAtNextFrame = () => {
      resizeFrame = null;
      if (disposed || !panelVisibleRef.current) return;
      const el = host.current;
      if (!el || el.clientWidth < 16 || el.clientHeight < 16) return;

      const activeBuf = term.buffer.active;
      const wasAtBottom = activeBuf.viewportY >= activeBuf.baseY;
      try {
        fit.fit();
      } catch {
        /* container chưa có kích thước */
      }
      if (wasAtBottom) {
        try {
          term.scrollToBottom();
        } catch {}
      }

      if (
        id !== null &&
        term.rows > 0 &&
        term.cols > 0 &&
        (term.rows !== lastSentRows || term.cols !== lastSentCols)
      ) {
        if (resizeTimer) clearTimeout(resizeTimer);
        resizeTimer = window.setTimeout(() => {
          resizeTimer = null;
          if (disposed || id === null) return;
          if (term.rows <= 0 || term.cols <= 0) return;
          if (term.rows === lastSentRows && term.cols === lastSentCols) return;
          lastSentRows = term.rows;
          lastSentCols = term.cols;
          invoke("pty_resize", { sessionId: id, rows: term.rows, cols: term.cols }).catch(() => {});
        }, 90);
      }
    };
    const handleResize = () => {
      // ResizeObserver can batch several geometry changes before a paint (especially while
      // dragging a divider). Fit once at the next compositor frame, then keep the existing
      // debounced PTY resize so the shell itself is not redrawn for every pixel moved.
      if (!disposed && resizeFrame === null) resizeFrame = requestAnimationFrame(fitAtNextFrame);
    };
    refitRef.current = handleResize;

    visibilityHandlerRef.current = (visible) => {
      const effectiveVisible = visible && !document.hidden;
      if (webglReleaseTimer) {
        clearTimeout(webglReleaseTimer);
        webglReleaseTimer = null;
      }
      if (effectiveVisible) {
        attachWebgl();
        handleResize();
        term.refresh(0, Math.max(0, term.rows - 1));
        return;
      }

      // Đợi animation chuyển workspace hoặc thu nhỏ cửa sổ xong rồi mới trả GPU texture.
      webglReleaseTimer = setTimeout(() => {
        const gl = webglRef.current;
        if (!gl) return;
        webglRef.current = null;
        gl.dispose();
      }, HIDDEN_WEBGL_RELEASE_MS);
    };

    const onVisibilityChange = () => {
      visibilityHandlerRef.current(panelVisibleRef.current);
    };
    document.addEventListener("visibilitychange", onVisibilityChange);

    const ro = new ResizeObserver(() => {
      handleResize();
    });
    ro.observe(host.current);
    window.addEventListener("resize", handleResize);

    // Cố ý KHÔNG dùng `term.onTitleChange` (OSC 0/2) để đặt tên panel: ConPTY khởi động
    // với tiêu đề console *thừa kế từ tiến trình cha*, nên panel vừa mở đã mang một cái
    // tên chẳng liên quan (đo được: "shore"). Tên app lấy từ OSC 133;C — do chính shell
    // của ta phát ra lúc bấm Enter — chắc chắn hơn hẳn.
    const tracker = new Osc133Tracker(
      term,
      (newBlocks) => {
        if (!disposed) setBlocks(newBlocks);
      },
      (cmd) => {
        if (!disposed) setRunning(cmd);
      },
      () => {
        if (queuedDrainTimer) {
          clearTimeout(queuedDrainTimer);
          queuedDrainTimer = null;
        }
        drainQueuedCommands();
      },
    );
    trackerRef.current = tracker;

    // OSC 7 — shell báo thư mục hiện tại sau mỗi prompt. Đây là nguồn duy nhất biết được
    // `cd` đã đi đâu; `opts.cwd` chỉ là thư mục lúc *mở* panel và đứng yên mãi mãi.
    const oscCwd = term.parser.registerOscHandler(7, (data) => {
      if (disposed) return true;
      const m = /^file:\/\/[^/]*\/(.*)$/.exec(data.trim());
      if (m) {
        try {
          const path = decodeURIComponent(m[1]).replace(/\//g, "\\").replace(/\\+$/, "");
          if (path) {
            cwdRef.current = path;
            setCwd(path);
          }
        } catch {
          /* đường dẫn mã hoá hỏng — bỏ qua, thà giữ giá trị cũ */
        }
      }
      return true;
    });

    term.attachCustomKeyEventHandler((e: KeyboardEvent) => {
      const isKey = (letter: string, code: number) => {
        const lower = letter.toLowerCase();
        const upper = letter.toUpperCase();
        return (
          e.code === `Key${upper}` ||
          e.keyCode === code ||
          e.which === code ||
          e.key === lower ||
          e.key === upper
        );
      };

      if (e.type === "keydown") {
        // Ctrl+C / Ctrl+Shift+C: đang bôi đen thì copy, không bôi đen thì để nguyên cho shell ngắt lệnh.
        if (e.ctrlKey && !e.altKey && isKey("c", 67)) {
          if (term.hasSelection()) {
            writeClipboardText(term.getSelection()).catch(() => {});
            term.clearSelection();
            e.preventDefault();
            return false;
          }
          if (e.shiftKey) {
            e.preventDefault();
            return false;
          }
          // Không bôi đen: để nguyên 0x03 đi xuống shell như mọi terminal.
          return true;
        }

        // Alt+V: Nếu clipboard có ảnh -> lưu chuẩn agy (`clipboard_temp_N.jpg`) và dán `[#image-N] `; ngược lại gửi `\x1bv`.
        if (e.altKey && !e.ctrlKey && !e.shiftKey && !e.metaKey && isKey("v", 86)) {
          e.preventDefault();
          e.stopPropagation();
          handleTerminalAgyImagePaste({ term, sendBytes, fallbackToEscV: true });
          return false;
        }

        // Ctrl+Shift+Alt+V: Fallback lưu ảnh clipboard ra %TEMP% và chèn đường dẫn vào PTY.
        if (e.ctrlKey && e.shiftKey && e.altKey && !e.metaKey && isKey("v", 86)) {
          e.preventDefault();
          e.stopPropagation();
          handleTerminalFallbackImagePaste(term);
          return false;
        }

        // Ctrl+V / Ctrl+Shift+V: Nếu Ctrl+V và clipboard có ảnh thì gửi raw byte \x16; ngược lại dán text.
        if (e.ctrlKey && !e.altKey && !e.metaKey && isKey("v", 86)) {
          e.preventDefault();
          e.stopPropagation();
          handleTerminalPasteShortcut({
            term,
            sendBytes,
            allowImageRawByte: !e.shiftKey,
          });
          return false;
        }

        // Ctrl+X: Cut vùng chọn trong terminal.
        if (e.ctrlKey && !e.altKey && !e.shiftKey && isKey("x", 88)) {
          if (term.hasSelection()) {
            writeClipboardText(term.getSelection()).catch(() => {});
            term.clearSelection();
            e.preventDefault();
            return false;
          }
        }

        // Ctrl+Shift+A: Chọn tất cả nội dung trong terminal (nhường Ctrl+A thường cho readline/vim/tmux).
        if (e.ctrlKey && e.shiftKey && !e.altKey && isKey("a", 65)) {
          term.selectAll();
          e.preventDefault();
          return false;
        }

        // Ctrl+Shift+L: Xóa scrollback terminal (nhường Ctrl+L thường cho shell redraw).
        if (e.ctrlKey && e.shiftKey && !e.altKey && isKey("l", 76)) {
          term.clear();
          e.preventDefault();
          return false;
        }

        // Chuyển khối lệnh OSC 133
        if (e.ctrlKey) {
          if (e.key === "ArrowUp" || e.code === "ArrowUp") {
            e.preventDefault();
            tracker.jumpToPreviousCommand();
            return false;
          } else if (e.key === "ArrowDown" || e.code === "ArrowDown") {
            e.preventDefault();
            tracker.jumpToNextCommand();
            return false;
          }
        }
      }
      return true;
    });

    const linkDisposable = registerFileLinkProvider(term, () => cwdRef.current, (resolvedPath) => {
      useSessions.getState().openPreview(resolvedPath, "row");
    }, (url) => {
      useSessions.getState().openWeb(url, "row");
    });

    const onRunCommand = (e: Event) => {
      if (disposed) return;
      const custom = e as CustomEvent<{ cmd: string; panelKey?: string }>;
      if (!custom.detail?.cmd) return;
      if (custom.detail.panelKey && custom.detail.panelKey !== panelKeyRef.current) return;
      if (!custom.detail.panelKey && !panelVisibleRef.current) return;
      e.preventDefault();
      const cmdBytes = encodeRunCommand(custom.detail.cmd);
      for (let i = 0; i < cmdBytes.length; i++) pendingIn.push(cmdBytes[i]);
      flush();
    };
    window.addEventListener("binbox:run-command", onRunCommand);

    const activePanelKey = panelKeyRef.current;
    if (activePanelKey) {
      mountedPtyPanels.add(activePanelKey);
    }

    return () => {
      disposed = true;
      if (activePanelKey) {
        mountedPtyPanels.delete(activePanelKey);
        // Chỉ xóa hàng đợi lệnh nếu session thật sự đã spawn (tránh React StrictMode mount #1 xóa mất lệnh trước mount #2).
        if (id !== null) queuedPanelCommands.delete(activePanelKey);
      }
      if (queuedDrainTimer) clearTimeout(queuedDrainTimer);
      if (webglReleaseTimer) clearTimeout(webglReleaseTimer);
      if (webglRefreshTimer) clearTimeout(webglRefreshTimer);
      if (initialFitFrame !== null) cancelAnimationFrame(initialFitFrame);
      if (flushFrame !== null) cancelAnimationFrame(flushFrame);
      if (flushTimer) clearTimeout(flushTimer);
      visibilityHandlerRef.current = () => undefined;
      refitRef.current = () => {};
      document.removeEventListener("visibilitychange", onVisibilityChange);
      ro.disconnect();
      window.removeEventListener("resize", handleResize);
      window.removeEventListener("binbox:run-command", onRunCommand);
      if (resizeFrame !== null) cancelAnimationFrame(resizeFrame);
      if (resizeTimer) clearTimeout(resizeTimer);
      flushRef.current = () => {};
      sendBytesRef.current = () => {};
      linkDisposable.dispose();
      oscCwd.dispose();
      tracker.dispose();
      if (trackerRef.current === tracker) trackerRef.current = null;
      if (webglRef.current) {
        const gl = webglRef.current;
        webglRef.current = null;
        try { gl.dispose(); } catch {}
      }
      if (id !== null) invoke("pty_kill", { sessionId: id }).catch(() => {});
      term.dispose();
      if (termRef.current === term) termRef.current = null;
    };
  }, []);

  useEffect(() => {
    panelVisibleRef.current = opts.panelVisible !== false;
    visibilityHandlerRef.current(panelVisibleRef.current);
    if (panelVisibleRef.current) flushRef.current();
  }, [opts.panelVisible]);

  // Đổi ảnh nền hoặc đổi scheme thì bảng màu mới phải vào ngay, không đợi mở lại terminal.
  useEffect(() => {
    if (termRef.current && opts.theme) termRef.current.options.theme = opts.theme;
  }, [opts.theme]);

  // Xterm cho phép đổi giới hạn lúc đang chạy và tự cắt phần buffer vượt quá mức mới.
  // Nhờ vậy user không cần đóng agent/terminal chỉ để áp dụng cấu hình RAM mới.
  useEffect(() => {
    if (termRef.current) termRef.current.options.scrollback = normalizeScrollback(opts.scrollback);
  }, [opts.scrollback]);

  useEffect(() => {
    if (termRef.current && opts.fontSize) {
      termRef.current.options.fontSize = opts.fontSize;
      refitRef.current();
    }
  }, [opts.fontSize]);

  useEffect(() => {
    if (termRef.current && opts.cursorStyle) termRef.current.options.cursorStyle = opts.cursorStyle;
  }, [opts.cursorStyle]);

  const copyLastOutput = useCallback(() => {
    if (!trackerRef.current) return;
    const all = trackerRef.current.getBlocks();
    if (all.length > 0) {
      const last = all[all.length - 1];
      const text = trackerRef.current.getBlockOutput(last);
      writeClipboardText(text).catch(() => {});
    }
  }, []);

  const jumpPrev = useCallback(() => trackerRef.current?.jumpToPreviousCommand(), []);
  const jumpNext = useCallback(() => trackerRef.current?.jumpToNextCommand(), []);
  const sendBytes = useCallback((bytes: number[]) => sendBytesRef.current(bytes), []);

  return {
    sessionId,
    state,
    error,
    term: termRef,
    blocks,
    running,
    cwd,
    copyLastOutput,
    jumpPrev,
    jumpNext,
    sendBytes,
  };
}
