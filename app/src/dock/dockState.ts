import { useThemeStore } from "../theme/useTheme";

let typingTimer: number | null = null;

/**
 * Thông báo khi người dùng gõ phím trong terminal để kích hoạt Typing Ghost Mode cho Dock.
 * Tôn trọng công tắc `opts.dockAntiOcclusion` trong Settings (Workspace).
 */
export function notifyTerminalTyping() {
  if (typeof document === "undefined") return;

  if (useThemeStore.getState().opts.dockAntiOcclusion === false) {
    if (typingTimer !== null) {
      window.clearTimeout(typingTimer);
      typingTimer = null;
    }
    document.body.classList.remove("terminal-typing");
    return;
  }

  if (typingTimer !== null) {
    window.clearTimeout(typingTimer);
  } else {
    document.body.classList.add("terminal-typing");
  }

  typingTimer = window.setTimeout(() => {
    document.body.classList.remove("terminal-typing");
    typingTimer = null;
  }, 1200);
}
