import { invoke } from "@tauri-apps/api/core";
import type { Terminal } from "@xterm/xterm";

/**
 * Đọc văn bản từ Clipboard đa tầng:
 * 1. Ưu tiên Win32 API native `app_clipboard_read_text` (100% tin cậy, không bao giờ bị chặn quyền).
 * 2. Fallback sang `navigator.clipboard.readText()`.
 */
export async function readClipboardText(): Promise<string> {
  try {
    const text = await invoke<string>("app_clipboard_read_text");
    if (text && typeof text === "string") return text;
  } catch {
    // Không phải môi trường Tauri hoặc lệnh native không sẵn sàng
  }

  try {
    if (typeof navigator !== "undefined" && navigator.clipboard?.readText) {
      const text = await navigator.clipboard.readText();
      if (text) return text;
    }
  } catch {
    // Bị trình duyệt chặn quyền hoặc không có user gesture
  }

  return "";
}

/**
 * Ghi văn bản vào Clipboard đa tầng:
 * 1. Ghi trực tiếp qua Win32 API native `app_clipboard_write_text`.
 * 2. Đồng thời gọi `navigator.clipboard.writeText()` để đồng bộ context web.
 */
export async function writeClipboardText(text: string): Promise<void> {
  if (!text) return;
  try {
    await invoke("app_clipboard_write_text", { text });
    return;
  } catch {}

  if (typeof navigator !== "undefined" && navigator.clipboard?.writeText) {
    await navigator.clipboard.writeText(text);
    return;
  }

  throw new Error("Clipboard write unavailable");
}

/** Kiểm tra OS Clipboard hiện có dữ liệu ảnh (PNG / DIB / Bitmap) hay không. */
export async function hasClipboardImage(): Promise<boolean> {
  try {
    return await invoke<boolean>("app_clipboard_has_image");
  } catch {
    // Fallback cho môi trường web preview không có Tauri bridge.
    try {
      if (typeof navigator !== "undefined" && navigator.clipboard?.read) {
        const items = await navigator.clipboard.read();
        return items.some((item) => item.types.some((t) => t.startsWith("image/")));
      }
    } catch {}
    return false;
  }
}

/** Lưu ảnh từ Windows Clipboard ra `%TEMP%\binbox-paste-<timestamp>.png`. */
export async function saveClipboardImageTemp(): Promise<string> {
  return invoke<string>("app_clipboard_save_image_temp");
}

/**
 * Lưu ảnh từ Windows Clipboard theo chuẩn `agy-clipboard-paster`:
 * `%USERPROFILE%\clipboard_temp_<N>.jpg` và trả về slot `N` (hoặc `null` nếu không có ảnh).
 */
export async function saveClipboardAgyImage(): Promise<number | null> {
  try {
    const slot = await invoke<number | null>("app_clipboard_save_agy_image");
    return typeof slot === "number" && slot > 0 ? slot : null;
  } catch {
    return null;
  }
}

/** Sao chép file ảnh kéo-thả vào `%TEMP%\binbox-paste-<timestamp>.<ext>`. */
export async function saveDroppedImageTemp(path: string): Promise<string> {
  return invoke<string>("app_save_dropped_image_temp", { path });
}

const IMAGE_EXT_RE = /\.(png|jpe?g|gif|webp|bmp|ico|tiff?|avif)$/i;

export function isImageFilePath(path: string): boolean {
  return IMAGE_EXT_RE.test(path);
}

export function formatPathForTerminal(path: string): string {
  return /\s/.test(path) ? `"${path}"` : path;
}

/**
 * Xử lý phím Ctrl+V / Ctrl+Shift+V cho terminal:
 * - Nếu là Ctrl+V và OS Clipboard có ảnh: gửi raw byte `\x16` xuống PTY để CLI tự đọc ảnh.
 * - Ngược lại: đọc text từ clipboard và dán qua `term.paste`.
 */
export function handleTerminalPasteShortcut(opts: {
  term: Terminal;
  sendBytes: (bytes: number[]) => void;
  allowImageRawByte: boolean;
}): void {
  const { term, sendBytes, allowImageRawByte } = opts;
  const pasteTextFallback = () => {
    readClipboardText()
      .then((t) => {
        if (t) term.paste(t);
      })
      .catch(() => {});
  };

  if (!allowImageRawByte) {
    pasteTextFallback();
    return;
  }

  hasClipboardImage()
    .then((hasImg) => {
      if (hasImg) {
        sendBytes([0x16]);
      } else {
        pasteTextFallback();
      }
    })
    .catch(pasteTextFallback);
}

/** Cơ chế dự phòng (Ctrl+Shift+Alt+V): lưu ảnh clipboard ra %TEMP% và chèn đường dẫn vào PTY. */
export function handleTerminalFallbackImagePaste(term: Terminal): void {
  saveClipboardImageTemp()
    .then((filePath) => {
      if (filePath) term.paste(formatPathForTerminal(filePath));
    })
    .catch(() => {});
}

/**
 * Dán ảnh theo chuẩn `agy-clipboard-paster` (`Alt+V`):
 * - Nếu clipboard có ảnh (hoặc file ảnh): lưu `%USERPROFILE%\clipboard_temp_<N>.jpg` và dán `[#image-N] `.
 * - Nếu không có ảnh và `fallbackToEscV = true`: gửi Escape sequence `\x1bv` xuống PTY.
 */
export function handleTerminalAgyImagePaste(opts: {
  term: Terminal;
  sendBytes: (bytes: number[]) => void;
  fallbackToEscV: boolean;
}): void {
  const { term, sendBytes, fallbackToEscV } = opts;
  saveClipboardAgyImage()
    .then((slot) => {
      if (slot !== null) {
        term.paste(`[#image-${slot}] `);
      } else if (fallbackToEscV) {
        sendBytes([0x1b, 0x76]);
      }
    })
    .catch(() => {
      if (fallbackToEscV) sendBytes([0x1b, 0x76]);
    });
}
