import { memo, useCallback, useEffect, useRef, useState } from "react";
import { ArrowDown, ArrowUp, Copy } from "lucide-react";
import { invoke } from "@tauri-apps/api/core";
import { usePty } from "./usePty";
import { useSessions } from "../store/sessions";
import { PanelHeader, type HeadAction } from "../panel/PanelHeader";
import { useThemeStore } from "../theme/useTheme";
import { ContextMenu, useContextMenu, type MenuItem } from "../ui/ContextMenu";
import {
  formatPathForTerminal,
  handleTerminalAgyImagePaste,
  handleTerminalFallbackImagePaste,
  handleTerminalPasteShortcut,
  isImageFilePath,
  readClipboardText,
  saveDroppedImageTemp,
  writeClipboardText,
} from "./clipboard";
import type { ITheme } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";

type Props = {
  panelKey?: string;
  shell?: string;
  cwd?: string;
  theme?: ITheme;
  visible?: boolean;
};

/**
 * Một panel terminal.
 *
 * Tiêu đề không còn ghi cứng "pwsh". Chạy `vim`, `htop`, `npm run dev` thì thanh trên
 * phải nói đúng thứ đang chạy — có nhiều panel mở cùng lúc thì đó là cách duy nhất
 * để phân biệt chúng bằng mắt.
 */
export const TerminalPanel = memo(function TerminalPanel({ panelKey, shell, cwd, theme, visible }: Props) {
  const host = useRef<HTMLDivElement>(null);
  const scrollback = useThemeStore((s) => s.opts.terminalScrollback);
  const fontSize = useThemeStore((s) => s.opts.terminalFontSize);
  const cursorStyle = useThemeStore((s) => s.opts.terminalCursorStyle);

  const { state, error, blocks, running, cwd: liveCwd, copyLastOutput, jumpPrev, jumpNext, term, sendBytes } = usePty(
    host,
    { shell, cwd, theme, panelKey, panelVisible: visible, scrollback, fontSize, cursorStyle },
  );

  const { menu, openMenu, closeMenu } = useContextMenu();

  const focusTerminal = useCallback((e?: React.MouseEvent) => {
    if (panelKey) useSessions.getState().focus(panelKey);
    if (e && (e.target as HTMLElement | null)?.closest(".panel-head")) return;
    term.current?.focus();
  }, [panelKey, term]);

  const handleContextMenu = useCallback(
    (e: React.MouseEvent) => {
      e.preventDefault();
      e.stopPropagation();
      const t = term.current;
      t?.focus();
      const hasSel = t ? t.hasSelection() : false;

      const items: MenuItem[] = [
        {
          id: "emoji",
          label: "Emoji",
          shortcut: "Win+Period",
          onClick: () => {
            invoke("app_open_emoji_picker").catch(() => {});
          },
        },
        {
          id: "undo",
          label: "Undo",
          shortcut: "Ctrl+Z",
          onClick: () => {
            t?.input("\x1a");
          },
        },
        {
          id: "cut",
          label: "Cut",
          shortcut: "Ctrl+X",
          disabled: !hasSel,
          onClick: () => {
            if (t && t.hasSelection()) {
              writeClipboardText(t.getSelection()).catch(() => {});
              t.clearSelection();
            }
          },
        },
        {
          id: "copy",
          label: "Copy",
          shortcut: "Ctrl+C",
          disabled: !hasSel,
          onClick: () => {
            if (t && t.hasSelection()) {
              writeClipboardText(t.getSelection()).catch(() => {});
              t.clearSelection();
            }
          },
        },
        {
          id: "paste",
          label: "Paste",
          shortcut: "Ctrl+V",
          onClick: () => {
            if (t) {
              handleTerminalPasteShortcut({ term: t, sendBytes, allowImageRawByte: true });
              t.focus();
            }
          },
        },
        {
          id: "paste-agy-image",
          label: "Paste Image (agy [#image])",
          shortcut: "Alt+V",
          onClick: () => {
            if (t) {
              handleTerminalAgyImagePaste({ term: t, sendBytes, fallbackToEscV: false });
              t.focus();
            }
          },
        },
        {
          id: "paste-image-path",
          label: "Paste Image Path",
          shortcut: "Ctrl+Shift+Alt+V",
          onClick: () => {
            if (t) {
              handleTerminalFallbackImagePaste(t);
              t.focus();
            }
          },
        },
        {
          id: "paste-plain",
          label: "Paste as plain text",
          shortcut: "Ctrl+Shift+V",
          onClick: () => {
            readClipboardText().then((text) => {
              if (text && t) {
                t.paste(text);
                t.focus();
              }
            }).catch(() => {});
          },
        },
        {
          id: "select-all",
          label: "Select all",
          shortcut: "Ctrl+Shift+A",
          onClick: () => {
            t?.selectAll();
          },
        },
        {
          id: "clear",
          label: "Clear terminal",
          shortcut: "Ctrl+Shift+L",
          sep: true,
          onClick: () => {
            t?.clear();
          },
        },
        {
          id: "reset",
          label: "Reset terminal session",
          onClick: () => {
            t?.reset();
          },
        },
      ];

      openMenu(e, items);
    },
    [term, openMenu, sendBytes],
  );

  // Đẩy thư mục thật lên store để Ctrl+Shift+D nhân đôi panel *ở đúng chỗ shell đang đứng*,
  // chứ không phải chỗ nó được mở ra lúc đầu.
  const updatePanel = useSessions((s) => s.updatePanel);
  useEffect(() => {
    if (panelKey && liveCwd && liveCwd !== cwd) updatePanel(panelKey, { cwd: liveCwd });
  }, [panelKey, liveCwd, cwd, updatePanel]);

  const [detectedShell, setDetectedShell] = useState<string | null>(() => cachedDefaultShell);
  useEffect(() => {
    if (shell || detectedShell) return;
    let alive = true;
    resolveDefaultShell().then((resolved) => {
      if (alive && resolved) setDetectedShell(resolved);
    });
    return () => {
      alive = false;
    };
  }, [shell, detectedShell]);

  const lastBlock = blocks.length > 0 ? blocks[blocks.length - 1] : null;
  const title = appTitle(running, shell ?? detectedShell ?? undefined);

  // Lắng nghe sự kiện paste từ DOM (kể cả khi WebView2 dispatch DOM paste)
  useEffect(() => {
    const el = host.current;
    if (!el) return;
    const handleDomPaste = (e: ClipboardEvent) => {
      if (e.defaultPrevented || !term.current) return;
      const activeTerm = term.current;
      const text = e.clipboardData?.getData("text");
      if (text) {
        e.preventDefault();
        activeTerm.paste(text);
        return;
      }
      e.preventDefault();
      handleTerminalPasteShortcut({
        term: activeTerm,
        sendBytes,
        allowImageRawByte: true,
      });
    };
    el.addEventListener("paste", handleDomPaste);
    return () => el.removeEventListener("paste", handleDomPaste);
  }, [term, sendBytes]);

  // Nhận file kéo-thả vào khung terminal (từ Tauri onDragDropEvent ở App.tsx)
  useEffect(() => {
    const onDropFiles = (e: Event) => {
      const custom = e as CustomEvent<{ panelKey?: string; paths?: string[] }>;
      if (!custom.detail?.paths?.length) return;
      if (panelKey && custom.detail.panelKey !== panelKey) return;
      const activeTerm = term.current;
      if (!activeTerm) return;

      Promise.all(
        custom.detail.paths.map(async (p) => {
          if (isImageFilePath(p)) {
            try {
              const tempPath = await saveDroppedImageTemp(p);
              return formatPathForTerminal(tempPath);
            } catch {
              return formatPathForTerminal(p);
            }
          }
          return formatPathForTerminal(p);
        }),
      )
        .then((formatted) => {
          const payload = formatted.filter(Boolean).join(" ");
          if (payload) {
            activeTerm.paste(payload);
            activeTerm.focus();
          }
        })
        .catch(() => {});
    };
    window.addEventListener("binbox:terminal-drop-files", onDropFiles);
    return () => window.removeEventListener("binbox:terminal-drop-files", onDropFiles);
  }, [panelKey, term]);

  // Fallback bắt phím tắt cấp cửa sổ khi terminal panel đang được focus nhưng xterm-helper-textarea bị trượt focus
  useEffect(() => {
    if (visible === false) return;
    const onKeyDown = (e: KeyboardEvent) => {
      const activePanelKey = useSessions.getState().focused;
      if (!panelKey || activePanelKey !== panelKey) return;

      // Tuyệt đối không cướp phím/focus khi modal, palette hay menu đang mở.
      if (document.querySelector('[role="dialog"], [role="menu"], .head-menu')) {
        return;
      }

      const activeEl = document.activeElement;
      if (
        activeEl &&
        (activeEl.tagName === "INPUT" ||
          activeEl.tagName === "BUTTON" ||
          activeEl.tagName === "SELECT" ||
          activeEl.tagName === "A" ||
          (activeEl.tagName === "TEXTAREA" && !activeEl.classList.contains("xterm-helper-textarea")) ||
          activeEl.getAttribute("contenteditable") === "true" ||
          activeEl.matches('[role="tab"], [role="menuitem"], [role="option"]'))
      ) {
        return;
      }

      const helper = host.current?.querySelector(".xterm-helper-textarea");
      if (activeEl === helper) {
        return;
      }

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

      // Alt+V: Hỗ trợ dán ảnh chuẩn agy (`[#image-N] `) hoặc gửi Escape sequence \x1bv nếu không có ảnh
      if (e.altKey && !e.ctrlKey && !e.shiftKey && !e.metaKey && isKey("v", 86)) {
        e.preventDefault();
        e.stopPropagation();
        if (term.current) {
          handleTerminalAgyImagePaste({
            term: term.current,
            sendBytes,
            fallbackToEscV: true,
          });
          term.current.focus();
        } else {
          sendBytes([0x1b, 0x76]);
        }
        return;
      }

      // Ctrl+Shift+Alt+V: Fallback lưu ảnh clipboard ra %TEMP% và chèn đường dẫn vào PTY
      if (e.ctrlKey && e.shiftKey && e.altKey && !e.metaKey && isKey("v", 86)) {
        e.preventDefault();
        e.stopPropagation();
        if (term.current) {
          handleTerminalFallbackImagePaste(term.current);
          term.current.focus();
        }
        return;
      }

      // Ctrl+V / Ctrl+Shift+V
      if (e.ctrlKey && !e.altKey && !e.metaKey && isKey("v", 86)) {
        e.preventDefault();
        e.stopPropagation();
        if (term.current) {
          handleTerminalPasteShortcut({
            term: term.current,
            sendBytes,
            allowImageRawByte: !e.shiftKey,
          });
          term.current.focus();
        }
        return;
      }

      // Ctrl+C / Ctrl+Shift+C
      if (e.ctrlKey && !e.altKey && isKey("c", 67)) {
        if (term.current?.hasSelection()) {
          e.preventDefault();
          e.stopPropagation();
          writeClipboardText(term.current.getSelection()).catch(() => {});
          term.current.clearSelection();
          term.current.focus();
          return;
        }
      }

      // Ctrl+Shift+A: Chọn tất cả (nhường Ctrl+A thường cho readline/vim/tmux)
      if (e.ctrlKey && e.shiftKey && !e.altKey && isKey("a", 65)) {
        e.preventDefault();
        e.stopPropagation();
        term.current?.selectAll();
        term.current?.focus();
        return;
      }

      // Ctrl+X
      if (e.ctrlKey && !e.altKey && !e.shiftKey && isKey("x", 88)) {
        if (term.current?.hasSelection()) {
          e.preventDefault();
          e.stopPropagation();
          writeClipboardText(term.current.getSelection()).catch(() => {});
          term.current.clearSelection();
          term.current.focus();
          return;
        }
      }

      // Ctrl+Shift+L: Xóa scrollback terminal (nhường Ctrl+L thường cho shell redraw)
      if (e.ctrlKey && e.shiftKey && !e.altKey && isKey("l", 76)) {
        e.preventDefault();
        e.stopPropagation();
        term.current?.clear();
        term.current?.focus();
        return;
      }

      // Tự động kéo focus về terminal khi người dùng nhấn phím ký tự thông thường
      if (!e.ctrlKey && !e.altKey && !e.metaKey && e.key.length === 1) {
        term.current?.focus();
      }
    };

    window.addEventListener("keydown", onKeyDown, true);
    return () => window.removeEventListener("keydown", onKeyDown, true);
  }, [panelKey, term, sendBytes, visible]);

  const actions: HeadAction[] =
    blocks.length > 0
      ? [
          {
            id: "prev",
            label: "Jump to previous command (Ctrl+↑)",
            icon: <ArrowUp size={12} />,
            onClick: jumpPrev,
          },
          {
            id: "next",
            label: "Jump to next command (Ctrl+↓)",
            icon: <ArrowDown size={12} />,
            onClick: jumpNext,
          },
          {
            id: "copy",
            label: "Copy latest command output",
            icon: <Copy size={12} />,
            onClick: copyLastOutput,
          },
        ]
      : [];

  return (
    <div
      className="panel terminal-panel"
      data-panel-key={panelKey}
      onMouseDown={focusTerminal}
      onClick={focusTerminal}
    >
      <PanelHeader
        panelKey={panelKey}
        kind="term"
        title={title}
        subtitle={liveCwd ?? cwd}
        actions={actions}
        chips={
          <>
            {running && <span className="chip run">running</span>}
            {!running && lastBlock && (
              <span
                className={
                  "chip " + (lastBlock.status === "error" ? "err" : lastBlock.status === "success" ? "ok" : "run")
                }
              >
                {lastBlock.status === "error" ? `exit ${lastBlock.exitCode}` : "0 · ok"}
              </span>
            )}
            {state === "exited" && <span className="chip err">shell exited</span>}
            {state === "error" && (
              <span className="chip err" title={error}>
                {error}
              </span>
            )}
          </>
        }
      />
      <div
        className="term"
        ref={host}
        onContextMenu={handleContextMenu}
        onMouseDown={focusTerminal}
        onClick={focusTerminal}
      />
      <ContextMenu
        menu={menu}
        onClose={() => {
          closeMenu();
          focusTerminal();
        }}
      />
    </div>
  );
});

/**
 * Tên hiển thị của panel: lệnh đang chạy, hoặc tên shell khi rảnh.
 *
 * Nguồn duy nhất là OSC 133;C do chính prompt hook của ta phát ra — xem `pty/session.rs`.
 * OSC 0/2 (tiêu đề cửa sổ) trông có vẻ hợp lý hơn nhưng không dùng được: ConPTY khởi động
 * với tiêu đề console thừa kế từ tiến trình cha, nên panel mới mở đã mang tên linh tinh.
 */
function appTitle(running: string | null, shell?: string): string {
  if (running) {
    // Có payload thì `commandText` là dòng lệnh sạch; không có thì nó đọc từ buffer nên
    // còn dính prompt phía trước: "PS D:\x> npm run dev".
    const afterPrompt = running.includes("> ") ? running.slice(running.lastIndexOf("> ") + 2) : running;
    const first = afterPrompt.trim().split(/\s+/)[0];
    if (first) return baseName(first);
  }
  return baseName(shell ?? "powershell");
}

let cachedDefaultShell: string | null = null;
let defaultShellPromise: Promise<string | null> | null = null;

function resolveDefaultShell(): Promise<string | null> {
  if (cachedDefaultShell) return Promise.resolve(cachedDefaultShell);
  if (typeof window === "undefined" || !("__TAURI_INTERNALS__" in window)) {
    return Promise.resolve(null);
  }
  if (!defaultShellPromise) {
    defaultShellPromise = invoke<{ shell?: string }>("system_info")
      .then((info) => {
        cachedDefaultShell = info?.shell ? baseName(info.shell) : null;
        return cachedDefaultShell;
      })
      .catch(() => {
        defaultShellPromise = null;
        return null;
      });
  }
  return defaultShellPromise;
}

function baseName(p: string): string {
  const n = p.split(/[/\\]/).pop() ?? p;
  return n.replace(/\.exe$/i, "");
}
