import type { useSessions } from "../store/sessions";

type ActiveSession = Pick<ReturnType<typeof useSessions.getState>, "panels" | "lastFocusedTerminalKey" | "split">;

export function sendTerminalCommand(session: ActiveSession, panelKey: string, code: string): boolean {
  const cmd = code.trim();
  if (!cmd || !("__TAURI_INTERNALS__" in window)) return false;
  // Outgoing panels may still be visible while the store has switched workspace.
  if (!session.panels.some((p) => p.key === panelKey && p.type === "ai")) return false;
  const terminals = session.panels.filter((p) => p.type === undefined || p.type === "terminal");
  const target = terminals.find((p) => p.key === session.lastFocusedTerminalKey) ?? terminals[0];
  const key = target?.key ?? session.split("row", { type: "terminal" }, panelKey);
  if (!key) return false;
  // usePty acknowledges an accepted command, including the pre-mount queue.
  return !window.dispatchEvent(new CustomEvent("binbox:run-command", {
    cancelable: true,
    detail: { cmd, panelKey: key },
  }));
}

export function snippetWriteArgs(name: string, baseDir: string, code: string, confirmed: string | null) {
  const file = name.trim();
  const absolute = /^[a-z]:[\\/]/i;
  const path = absolute.test(file) ? file : `${baseDir.replace(/[\\/]+$/, "")}\\${file}`;
  // Validate the resolved path too: the terminal CWD can itself be a UNC or ADS path.
  if (!file || /^[\\/]/.test(file) || (!absolute.test(file) && !absolute.test(baseDir)) ||
      /[:<>"|?*\x00-\x1f]/.test(path.slice(2)) || /[. ](?:[\\/]|$)|[\\/]$/.test(path)) {
    throw new Error("Tên hoặc đường dẫn tệp không hợp lệ.");
  }
  const normalized = path.replace(/[\\/]+/g, "\\");
  if (confirmed !== null && confirmed !== normalized) {
    throw new Error("Thư mục làm việc đã thay đổi. Vui lòng xác nhận lại đường dẫn.");
  }
  return { path: normalized, content: code.replace(/^\uFEFF+/, ""), overwrite: confirmed === normalized };
}
