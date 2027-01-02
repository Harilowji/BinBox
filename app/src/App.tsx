import { lazy, memo, Suspense, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { Tiles } from "./layout/Tiles";
import type { Node } from "./layout/tree";
import { useSessions, type Panel, type PanelType, type Workspace } from "./store/sessions";
import { useTheme, useThemeStore } from "./theme/useTheme";
import { restoreTheme, TERM_OPACITY_MAX, TERM_OPACITY_MIN } from "./theme/palette";
import { confirmDiscard } from "./preview/dirty";
import { CommandPalette } from "./palette/CommandPalette";
import type { CommandItem } from "./palette/commands";
import { Titlebar, type WorkspaceTab } from "./titlebar/Titlebar";
import { Dock, type DockItem } from "./dock/Dock";
import { Folder, Globe, MonitorCog, Settings, Sparkles, Terminal } from "lucide-react";
import { setSurfaceBlocker, shellFloatRef } from "./web/surfaceVisibility";
import { BackgroundLayer } from "./components/BackgroundLayer";
import { useBackgroundStore, type BackgroundSettings } from "./store/settings";
import { safeListen, safeSubscribe } from "./utils/safeListen";

type SavedAppState = {
  layout?: Node | null;
  panels?: Panel[] | null;
  focused?: string | null;
  theme_opts?: unknown;
  workspaces?: Workspace[] | null;
  active_workspace_id?: string | null;
  background_settings?: Partial<BackgroundSettings> | null;
};

// Popup phụ trợ, không phải màn hình mặc định — nạp khi cần giống mọi panel khác trong Tiles.
const SettingsModal = lazy(() => import("./settings/SettingsModal").then(({ SettingsModal }) => ({ default: SettingsModal })));
import "./App.css";

const WINDOWS_NATIVE_FKEYS =
  "__TAURI_INTERNALS__" in window && navigator.userAgent.includes("Windows");
const WORKSPACE_NAV_REVEAL_MS = 1100;

export default function App() {
  const { xterm, source, wallpaper, opts, setOpts, refresh } = useTheme();
  // Chỉ theo dõi có panel hay không (boolean) để kéo thanh chia không re-render toàn bộ App.
  const tree = useSessions((s) => s.tree !== null);
  const split = useSessions((s) => s.split);
  const remove = useSessions((s) => s.remove);
  const move = useSessions((s) => s.move);
  const snapPanel = useSessions((s) => s.snapPanel);
  const openPreview = useSessions((s) => s.openPreview);
  const restore = useSessions((s) => s.restore);
  const createPanel = useSessions((s) => s.createPanel);
  const duplicate = useSessions((s) => s.duplicate);
  const hydrated = useSessions((s) => s.hydrated);
  const setHydrated = useSessions((s) => s.setHydrated);
  const cycleWorkspace = useSessions((s) => s.cycleWorkspace);
  const addWorkspace = useSessions((s) => s.addWorkspace);
  const [paletteOpen, setPaletteOpen] = useState(false);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [isFullscreen, setIsFullscreen] = useState(false);
  const [windowBlurred, setWindowBlurred] = useState(
    () => typeof document !== "undefined" && (document.hidden || !document.hasFocus()),
  );
  const paletteOpenRef = useRef(paletteOpen);
  paletteOpenRef.current = paletteOpen;
  const settingsOpenRef = useRef(settingsOpen);
  settingsOpenRef.current = settingsOpen;
  const backgroundMode = useBackgroundStore((s) => s.background.mode);
  const [navKeyboardReveal, setNavKeyboardReveal] = useState(false);
  const fullscreenState = useRef(false);
  const fullscreenTogglePending = useRef(false);
  const fullscreenTimerRef = useRef<number | null>(null);
  const workspaceNavTimerRef = useRef<number | null>(null);
  const panelFocusFrameRef = useRef<number | null>(null);

  const revealWorkspaceNav = useCallback(() => {
    setNavKeyboardReveal(true);
    if (workspaceNavTimerRef.current !== null) {
      window.clearTimeout(workspaceNavTimerRef.current);
    }
    workspaceNavTimerRef.current = window.setTimeout(() => {
      workspaceNavTimerRef.current = null;
      setNavKeyboardReveal(false);
    }, WORKSPACE_NAV_REVEAL_MS);
  }, []);

  const focusSelectedPanelInput = useCallback(() => {
    if (panelFocusFrameRef.current !== null) {
      window.cancelAnimationFrame(panelFocusFrameRef.current);
    }
    panelFocusFrameRef.current = window.requestAnimationFrame(() => {
      panelFocusFrameRef.current = null;
      const state = useSessions.getState();
      const key = state.focused;
      if (!key) return;
      const panelData = state.panels.find((p) => p.key === key);
      if (panelData?.type !== "web" && "__TAURI_INTERNALS__" in window) {
        try {
          void getCurrentWindow().setFocus().catch(() => {});
        } catch {}
      }
      const panel = document.querySelector<HTMLElement>(`[data-panel-key="${CSS.escape(key)}"]`);
      if (!panel || panel.classList.contains("hidden")) return;
      const terminalInput = panel.querySelector<HTMLElement>(".xterm-helper-textarea");
      (terminalInput ?? panel).focus({ preventScroll: true });
    });
  }, []);

  const blurActiveIfTerminal = useCallback(() => {
    const active = document.activeElement;
    if (active instanceof HTMLElement && active.classList.contains("xterm-helper-textarea")) {
      active.blur();
    }
  }, []);

  useEffect(() => {
    const syncBlur = () => setWindowBlurred(document.hidden || !document.hasFocus());
    window.addEventListener("focus", syncBlur);
    window.addEventListener("blur", syncBlur);
    document.addEventListener("visibilitychange", syncBlur);
    return () => {
      window.removeEventListener("focus", syncBlur);
      window.removeEventListener("blur", syncBlur);
      document.removeEventListener("visibilitychange", syncBlur);
    };
  }, []);

  useEffect(() => () => {
    if (workspaceNavTimerRef.current !== null) {
      window.clearTimeout(workspaceNavTimerRef.current);
    }
    if (fullscreenTimerRef.current !== null) {
      window.clearTimeout(fullscreenTimerRef.current);
    }
    if (panelFocusFrameRef.current !== null) {
      window.cancelAnimationFrame(panelFocusFrameRef.current);
    }
  }, []);

  const setFullscreen = useCallback((fullscreen: boolean) => {
    // WebView2 có thể phát cả accelerator native lẫn DOM keydown cho cùng một lần bấm.
    // Gửi trạng thái đích thay vì lệnh "toggle": nếu một sự kiện lọt qua hai đường thì
    // cả hai vẫn cùng yêu cầu một kết quả, không thể bật rồi tắt cửa sổ ngay lập tức.
    if (fullscreenTogglePending.current) return;
    fullscreenTogglePending.current = true;
    invoke<boolean>("app_window_set_fullscreen", { fullscreen })
      .then((actual) => {
        fullscreenState.current = actual;
        setIsFullscreen(actual);
      })
      .catch((error) => {
        invoke("frontend_error", { message: `fullscreen change failed: ${String(error)}` }).catch(() => {});
      })
      .finally(() => {
        if (fullscreenTimerRef.current !== null) {
          window.clearTimeout(fullscreenTimerRef.current);
        }
        fullscreenTimerRef.current = window.setTimeout(() => {
          fullscreenTimerRef.current = null;
          fullscreenTogglePending.current = false;
        }, 180);
      });
  }, []);

  const toggleFullscreen = useCallback(() => {
    setFullscreen(!fullscreenState.current);
  }, [setFullscreen]);

  useEffect(() => {
    // F11 là browser accelerator của WebView2 nên keydown trong document không đáng tin
    // khi focus đang ở iframe/xterm. Backend giữ phím ở tầng native rồi chuyển về đây.
    return safeListen<string>("app-shortcut", (event) => {
      if (event.payload === "toggle-fullscreen") toggleFullscreen();
    });
  }, [toggleFullscreen]);
  // Native browser overlay là cửa sổ riêng do main window sở hữu, nên Windows luôn vẽ nó
  // trên shell. Palette và Settings phải nói ra là mình đang mở để overlay tự ẩn đi;
  // không có bước này thì modal nằm *dưới* trang web và bấm không trúng.
  useEffect(() => {
    setSurfaceBlocker("palette", paletteOpen);
    return () => setSurfaceBlocker("palette", false);
  }, [paletteOpen]);

  useEffect(() => {
    setSurfaceBlocker("settings", settingsOpen);
    return () => setSurfaceBlocker("settings", false);
  }, [settingsOpen]);

  // Phím tắt bấm khi con trỏ đang ở trong trang web đi tới WebView2 của overlay, không tới
  // đây. Backend chỉ giữ đúng những tổ hợp Tethys gán rồi kể lại; dựng lại `KeyboardEvent`
  // để bảng phím tắt bên dưới vẫn là nguồn sự thật duy nhất.
  useEffect(() => {
    return safeListen<{
      label: string;
      key: string;
      code: string;
      ctrl: boolean;
      alt: boolean;
      shift: boolean;
    }>(
      "browser-key",
      (event) => {
        const { key, code, ctrl, alt, shift } = event.payload;
        window.dispatchEvent(
          new KeyboardEvent("keydown", {
            key,
            code,
            ctrlKey: ctrl,
            altKey: alt,
            shiftKey: shift,
            bubbles: true,
            cancelable: true,
          }),
        );
      },
    );
  }, []);

  // CSS controls the webview only; the actual Acrylic/Mica surface belongs to Windows.
  useEffect(() => {
    if (!("__TAURI_INTERNALS__" in window)) return;
    invoke("app_window_set_vibrancy", {
      enabled: opts.windowVibrancy !== false,
      dark: opts.dark,
    }).catch(() => {});
  }, [opts.windowVibrancy, opts.dark]);

  // Khởi động: kiểm tra boot hook đo đạc trước, nếu không có thì nạp state đã lưu.
  // `setHydrated` phải chạy ở **mọi** nhánh — `Tiles` không dựng panel nào trước đó,
  // để tránh spawn một shell rồi vứt đi ngay khi state đã lưu ghi đè lên panel mặc định.
  useEffect(() => {
    // Browser preview không có Tauri/ConPTY. TerminalPanel tạo IPC Channel thật nên sập
    // cả React tree; Explorer thì gọi `invoke` bọc try/catch nên chỉ tự hiện lỗi, an toàn
    // để designer soi chrome. Settings giờ là popup, không còn là panel — mở nó song song
    // là cách designer vẫn kiểm được toàn bộ chrome của nó.
    if (!("__TAURI_INTERNALS__" in window)) {
      const previewWorkspaces: Workspace[] = [
        {
          id: "preview-workspace-1",
          name: "Workspace 1",
          tree: { kind: "leaf", key: "preview-explorer-1" },
          panels: [{ key: "preview-explorer-1", type: "explorer" }],
          focused: "preview-explorer-1",
        },
        {
          id: "preview-workspace-2",
          name: "Motion Lab",
          tree: { kind: "leaf", key: "preview-explorer-2" },
          panels: [{ key: "preview-explorer-2", type: "explorer" }],
          focused: "preview-explorer-2",
        },
      ];
      const active = previewWorkspaces[0];
      restore(active.tree, active.panels, active.focused, previewWorkspaces, active.id);
      setSettingsOpen(true);
      setHydrated();
      return;
    }

    let cancelled = false;
    Promise.all([
      invoke<number>("boot_panels").catch(() => 1),
      invoke<string | null>("boot_preview").catch(() => null),
    ]).then(([bootPanels, bootPreview]) => {
      if (cancelled) return;
      if (bootPanels > 1) {
        for (let i = 1; i < bootPanels; i++) split(i % 2 === 1 ? "row" : "col");
        setHydrated();
        return;
      }
      if (bootPreview) {
        openPreview(bootPreview, "row");
        setHydrated();
        return;
      }

      invoke<SavedAppState | null>("storage_load_state")
        .then((saved) => {
          if (cancelled) return;
          if (saved) {
            if (saved.background_settings) {
              useBackgroundStore.getState().restoreBackground(saved.background_settings);
            }
            if (Array.isArray(saved.workspaces) && saved.workspaces.length > 0) {
              restore(
                saved.layout ?? null,
                saved.panels ?? [],
                saved.focused ?? null,
                saved.workspaces,
                saved.active_workspace_id ?? undefined,
              );
            } else if (saved.layout && saved.panels) {
              restore(saved.layout, saved.panels, saved.focused ?? null);
            }
            if (saved.theme_opts) setOpts(restoreTheme(saved.theme_opts));
          }
        })
        .catch(() => {})
        .finally(() => {
          if (cancelled) return;
          setHydrated();
          // Settings từng là một panel trong tile — state cũ lưu từ trước có thể còn giữ
          // một cái. Giờ nó là popup, nên dọn nốt panel loại đó ra khỏi workspace đang mở.
          const s = useSessions.getState();
          s.panels.filter((p) => p.type === "settings").forEach((p) => s.remove(p.key));
        });
    });
    return () => {
      cancelled = true;
    };
  }, [split, openPreview, restore, setOpts, setHydrated]);

  // Tự động lưu trạng thái khi layout, workspaces hoặc cài đặt thay đổi (debounce 500ms).
  // Lắng nghe thẳng trên Zustand store thay vì subscribe vào React state của App để kéo thanh
  // chia ở 60fps không làm re-render toàn bộ App, Titlebar hay Dock.
  useEffect(() => {
    if (!hydrated || !("__TAURI_INTERNALS__" in window)) return;
    let timer: number | null = null;
    const save = () => {
      const s = useSessions.getState();
      return invoke("storage_save_state", {
        state: {
          layout: s.tree,
          panels: s.panels,
          focused: s.focused,
          theme_opts: useThemeStore.getState().opts,
          workspaces: s.workspaces,
          active_workspace_id: s.activeWorkspaceId,
          background_settings: useBackgroundStore.getState().background,
        },
      });
    };
    const scheduleSave = () => {
      if (timer !== null) window.clearTimeout(timer);
      timer = window.setTimeout(() => {
        timer = null;
        save().catch(() => {});
      }, 500);
    };

    const unsubscribeClose = safeSubscribe((disposed) =>
      getCurrentWindow().onCloseRequested(async (event) => {
        if (disposed()) return;
        if (!confirmDiscard()) {
          event.preventDefault();
          return;
        }
        if (timer !== null) window.clearTimeout(timer);
        timer = null;
        await save().catch((error) => console.error("Could not save workspace:", error));
      }),
    );

    scheduleSave();
    const unsubSessions = useSessions.subscribe((next, prev) => {
      if (
        next.tree !== prev.tree ||
        next.panels !== prev.panels ||
        next.focused !== prev.focused ||
        next.workspaces !== prev.workspaces ||
        next.activeWorkspaceId !== prev.activeWorkspaceId
      ) {
        scheduleSave();
      }
    });
    const unsubTheme = useThemeStore.subscribe((next, prev) => {
      if (next.opts !== prev.opts) scheduleSave();
    });
    const unsubBg = useBackgroundStore.subscribe((next, prev) => {
      if (next.background !== prev.background) scheduleSave();
    });

    return () => {
      unsubscribeClose();
      unsubSessions();
      unsubTheme();
      unsubBg();
      if (timer !== null) window.clearTimeout(timer);
    };
  }, [hydrated]);

  // Kéo thả file từ bên ngoài vào cửa sổ -> mở Preview (race-free khi unmount sớm)
  useEffect(() => {
    // Vite preview has no Tauri bridge. Drag-and-drop remains native in the desktop
    // app, while this guard lets visual QA render without console errors.
    let webview: ReturnType<typeof getCurrentWebview>;
    try {
      webview = getCurrentWebview();
    } catch {
      return;
    }
    return safeSubscribe((isDisposed) =>
      webview.onDragDropEvent((event) => {
        if (isDisposed()) return;
        if (event.payload.type === "drop") {
          const paths = event.payload.paths;
          if (paths && paths.length > 0) {
            const pos = event.payload.position;
            const dpr = window.devicePixelRatio || 1;
            const el = pos ? document.elementFromPoint(pos.x / dpr, pos.y / dpr) : null;
            const termPanel = el?.closest(".terminal-panel") as HTMLElement | null;
            const panelKey = termPanel?.dataset.panelKey;
            if (panelKey) {
              window.dispatchEvent(
                new CustomEvent("binbox:terminal-drop-files", {
                  detail: { panelKey, paths },
                }),
              );
              return;
            }
            openPreview(paths[0], "row");
          }
        }
      }),
    );
  }, [openPreview]);

  // Đọc thẳng từ store thay vì đóng gói `opts` vào closure: hàm này bị cả handler phím tắt
  // lẫn bảng lệnh gọi, mà cả hai đều được nhớ (memo) — bắt qua closure là kẹp phải giá trị cũ.
  const stepTermOpacity = useCallback(
    (delta: number) => {
      const cur = useThemeStore.getState().opts.termOpacity ?? TERM_OPACITY_MAX;
      const next = Math.min(TERM_OPACITY_MAX, Math.max(TERM_OPACITY_MIN, +(cur + delta).toFixed(2)));
      setOpts({ termOpacity: next });
    },
    [setOpts],
  );

  /**
   * Mở panel loại này, nhưng chỉ **một** cái: đã có rồi thì đưa con trỏ về đó.
   *
   * Dành cho loại panel không mang trạng thái riêng — cài đặt và sysfetch đều đọc cùng
   * một nguồn, nên cái thứ hai là bản sao y hệt cái thứ nhất, chỉ tổ chiếm chỗ và nhân
   * đôi vòng đo mỗi giây. Terminal / explorer / web thì ngược lại: mỗi cái một cwd,
   * một session, nên mở bao nhiêu cái cũng có nghĩa.
   *
   * Phạm vi "một cái" là **trong workspace hiện tại**, vì `panels` của store là của
   * workspace đang mở — sang workspace khác vẫn mở được một cái của riêng nó.
   */
  const openOnce = useCallback((type: PanelType) => {
    const s = useSessions.getState();
    const open = s.panels.find((p) => p.type === type);
    if (open) s.focus(open.key);
    else s.createPanel({ type });
  }, []);

  const openSettings = useCallback(() => setSettingsOpen(true), []);
  const openSystem = useCallback(() => openOnce("system"), [openOnce]);

  // Phím tắt toàn cục: Command Palette và Layout navigation
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      // Fallback cho browser preview và nền tảng không dùng WebView2. Trên Windows bản
      // desktop, native handler sẽ đánh dấu F5 đã xử lý trước khi nó tới document.
      if (e.key === "F5") {
        e.preventDefault();
        e.stopPropagation();
        if (!WINDOWS_NATIVE_FKEYS) {
          window.dispatchEvent(new Event("binbox:web-reload"));
        }
        return;
      }

      // A real native fullscreen, so Windows chrome is gone as well. Capture phase keeps
      // both shortcuts available while focus is inside the xterm canvas.
      if (e.key === "F11") {
        e.preventDefault();
        e.stopPropagation();
        // Windows desktop đi duy nhất qua AcceleratorKeyPressed. DOM chỉ huỷ browser
        // default; gọi IPC thêm lần nữa ở đây chính là nguyên nhân bật rồi tắt ngay.
        if (!WINDOWS_NATIVE_FKEYS) toggleFullscreen();
        return;
      }
      if (e.altKey && !e.ctrlKey && !e.shiftKey && e.code === "Enter") {
        e.preventDefault();
        e.stopPropagation();
        toggleFullscreen();
        return;
      }

      if (
        (e.ctrlKey && e.key.toLowerCase() === "k") ||
        (e.ctrlKey && e.shiftKey && e.key.toLowerCase() === "p") ||
        e.key === "F1"
      ) {
        e.preventDefault();
        e.stopPropagation();
        if (settingsOpenRef.current) setSettingsOpen(false);
        setPaletteOpen((prev) => !prev);
        return;
      }

      // Ctrl+, — quy ước mở cài đặt của gần như mọi editor (mutually exclusive với palette).
      if (e.ctrlKey && !e.shiftKey && !e.altKey && e.key === ",") {
        e.preventDefault();
        e.stopPropagation();
        if (paletteOpenRef.current) setPaletteOpen(false);
        setSettingsOpen((prev) => !prev);
        return;
      }

      // Không cho phím tắt layout/workspace chạy xuyên qua modal đang mở.
      if (paletteOpenRef.current || settingsOpenRef.current) {
        return;
      }

      // Ctrl+1 / Ctrl+3 step through workspaces with wraparound. Keep this ahead of
      // xterm so the shell never receives the digit after the workspace has changed.
      if (e.ctrlKey && !e.shiftKey && !e.altKey && !e.metaKey) {
        const step = /^(?:Digit|Numpad)1$/.test(e.code)
          ? -1
          : /^(?:Digit|Numpad)3$/.test(e.code)
            ? 1
            : null;
        if (step) {
          e.preventDefault();
          e.stopPropagation();
          blurActiveIfTerminal();
          cycleWorkspace(step);
          revealWorkspaceNav();
          focusSelectedPanelInput();
          return;
        }
        // Ctrl+Tab sang panel kế tiếp. `stopPropagation` bắt buộc: chỉ `preventDefault`
        // thì xterm vẫn nuốt phím và gửi một ký tự tab xuống shell sau khi đã chuyển panel.
        if (e.code === "Tab") {
          e.preventDefault();
          e.stopPropagation();
          move(1);
          focusSelectedPanelInput();
          return;
        }
      }

      // Alt+1…9 nhảy thẳng tới workspace; Alt+T/W tạo và đóng workspace.
      //
      // So bằng `e.code` chứ không `e.key`: trên Windows, Alt+<số> đi qua bảng layout nên
      // `e.key` có thể ra ký tự khác hẳn (và Alt+<số> ở numpad chính là lối gõ Alt-code).
      // `stopPropagation` bắt buộc — chỉ `preventDefault` thì xterm vẫn nuốt phím và gửi
      // `ESC` + chữ số xuống shell, tức là chuyển workspace xong shell lại ăn thêm một phím.
      if (
        e.altKey &&
        !e.ctrlKey &&
        !e.shiftKey &&
        !e.metaKey &&
        useThemeStore.getState().opts.workspaceAltKeys !== false
      ) {
        if (e.code === "KeyT" || e.code === "KeyW") {
          e.preventDefault();
          e.stopPropagation();
          blurActiveIfTerminal();
          const s = useSessions.getState();
          if (e.code === "KeyT") {
            addWorkspace(
              undefined,
              "__TAURI_INTERNALS__" in window ? undefined : { type: "explorer" },
            );
          } else {
            s.removeWorkspace(s.activeWorkspaceId);
          }
          revealWorkspaceNav();
          focusSelectedPanelInput();
          return;
        }

        const m = /^(?:Digit|Numpad)([1-9])$/.exec(e.code);
        if (m) {
          e.preventDefault();
          e.stopPropagation();
          const s = useSessions.getState();
          const target = s.workspaces[Number(m[1]) - 1];
          if (target) {
            blurActiveIfTerminal();
            s.switchWorkspace(target.id);
            revealWorkspaceNav();
            focusSelectedPanelInput();
          }
          return;
        }
      }

      // Snap kiểu Windows: chỉ sắp lại block hiện có, không spawn terminal/block mới.
      // Windows có thể giữ Super + mũi tên ở mức hệ điều hành, nên Ctrl+Alt+ mũi tên là
      // alias tin cậy khi WebView không nhận được phím Win.
      if ((e.metaKey || (e.ctrlKey && e.altKey)) && !e.shiftKey) {
        const direction =
          e.code === "ArrowLeft" ? "left" :
          e.code === "ArrowRight" ? "right" :
          e.code === "ArrowUp" ? "top" :
          e.code === "ArrowDown" ? "bottom" : null;
        if (direction) {
          const cur = useSessions.getState().focused;
          if (cur) {
            e.preventDefault();
            e.stopPropagation();
            snapPanel(cur, direction);
          }
          return;
        }
      }

      // Ctrl+T / Ctrl+W kiểu tab trình duyệt. `stopPropagation` là bắt buộc chứ không thừa:
      // chỉ `preventDefault` thì sự kiện vẫn xuống tới textarea của xterm và shell vẫn nhận
      // Ctrl+W như lệnh xoá lùi một từ — đóng block xong lại mất luôn một từ đang gõ.
      if (
        e.ctrlKey &&
        !e.shiftKey &&
        !e.altKey &&
        useThemeStore.getState().opts.tabShortcuts !== false
      ) {
        const c = e.key.toLowerCase();
        if (c === "t" || c === "w") {
          e.preventDefault();
          e.stopPropagation();
          if (c === "t") {
            createPanel({ type: "terminal" });
            focusSelectedPanelInput();
          } else {
            const cur = useSessions.getState().focused;
            if (cur) {
              remove(cur);
              if (useSessions.getState().focused !== cur) focusSelectedPanelInput();
            }
          }
          return;
        }
      }

      if (!e.ctrlKey || !e.shiftKey) return;

      // Dùng `e.code` chứ không `e.key`: giữ Shift thì `[` thành `{`, so theo ký tự sẽ trượt.
      if (e.code === "BracketLeft") {
        e.preventDefault();
        stepTermOpacity(-0.05);
        return;
      }
      if (e.code === "BracketRight") {
        e.preventDefault();
        stepTermOpacity(+0.05);
        return;
      }

      // Phím layout phải dựa vào `code`, không dựa vào ký tự sinh ra: bộ gõ/keyboard layout
      // có thể biến Ctrl+Shift+E thành ký tự khác dù người dùng vẫn bấm đúng phím E.
      // Chặn propagation để xterm và TUI không nhận thêm tổ hợp sau khi block đã được chia.
      if (e.code === "KeyE") {
        e.preventDefault();
        e.stopPropagation();
        const cur = useSessions.getState().focused;
        if (cur) snapPanel(cur, "right");
      } else if (e.code === "KeyO") {
        e.preventDefault();
        e.stopPropagation();
        const cur = useSessions.getState().focused;
        if (cur) snapPanel(cur, "bottom");
      } else if (e.code === "KeyD") {
        e.preventDefault();
        e.stopPropagation();
        duplicate();
        focusSelectedPanelInput();
      } else if (e.code === "KeyW") {
        e.preventDefault();
        e.stopPropagation();
        const cur = useSessions.getState().focused;
        if (cur) {
          remove(cur);
          if (useSessions.getState().focused !== cur) focusSelectedPanelInput();
        }
      }
    };
    window.addEventListener("keydown", onKey, { capture: true });
    return () => window.removeEventListener("keydown", onKey, { capture: true });
  }, [remove, move, snapPanel, stepTermOpacity, duplicate, openSettings, createPanel, cycleWorkspace, addWorkspace, toggleFullscreen, focusSelectedPanelInput, revealWorkspaceNav, blurActiveIfTerminal]);

  const commands: CommandItem[] = useMemo(
    () => [
      {
        id: "split_right",
        title: "Place selected panel to the right",
        category: "Layout",
        shortcut: "Ctrl+Shift+E",
        action: () => {
          const cur = useSessions.getState().focused;
          if (cur) snapPanel(cur, "right");
        },
      },
      {
        id: "split_down",
        title: "Place selected panel below",
        category: "Layout",
        shortcut: "Ctrl+Shift+O",
        action: () => {
          const cur = useSessions.getState().focused;
          if (cur) snapPanel(cur, "bottom");
        },
      },
      {
        id: "close_panel",
        title: "Close selected panel",
        category: "Layout",
        shortcut: "Ctrl+Shift+W",
        action: () => {
          const cur = useSessions.getState().focused;
          if (cur) remove(cur);
        },
      },
      {
        id: "next_panel",
        title: "Go to next panel",
        category: "Layout",
        shortcut: "Ctrl+Tab",
        action: () => {
          move(1);
          focusSelectedPanelInput();
        },
      },
      {
        id: "open_explorer",
        title: "Open file explorer",
        category: "Widget",
        action: () => {
          createPanel({ type: "explorer" });
          focusSelectedPanelInput();
        },
      },
      {
        id: "open_web",
        title: "Open web browser",
        category: "Widget",
        action: () => {
          createPanel({ type: "web" });
          focusSelectedPanelInput();
        },
      },
      {
        id: "open_system",
        title: "Open system information",
        category: "Widget",
        action: () => {
          openSystem();
          focusSelectedPanelInput();
        },
      },
      {
        id: "open_terminal",
        title: "Open new terminal",
        category: "Widget",
        action: () => {
          createPanel({ type: "terminal" });
          focusSelectedPanelInput();
        },
      },
      {
        id: "open_ai",
        title: "Open AI Agent Assistant",
        category: "Widget",
        action: () => {
          createPanel({ type: "ai" });
          focusSelectedPanelInput();
        },
      },
      {
        id: "duplicate_panel",
        title: "Duplicate panel with the same working directory",
        category: "Layout",
        shortcut: "Ctrl+Shift+D",
        action: () => {
          duplicate();
        },
      },
      {
        id: "open_settings",
        title: "Open settings",
        category: "Settings",
        shortcut: "Ctrl+,",
        action: () => {
          openSettings();
        },
      },
      {
        id: "layout_spiral",
        title: "Use spiral split layout (default)",
        category: "Layout",
        action: () => {
          setOpts({ layoutMode: "spiral" });
        },
      },
      {
        id: "layout_dwindle",
        title: "Split panels along their longest side",
        category: "Layout",
        action: () => {
          setOpts({ layoutMode: "dwindle" });
        },
      },
      {
        id: "layout_manual",
        title: "Always split panels to the right",
        category: "Layout",
        action: () => {
          setOpts({ layoutMode: "manual" });
        },
      },
      {
        id: "toggle_tabkeys",
        title: "Toggle whether Ctrl+T / Ctrl+W are handled by the app or shell",
        category: "Settings",
        action: () => {
          setOpts({ tabShortcuts: !useThemeStore.getState().opts.tabShortcuts });
        },
      },
      {
        id: "toggle_wskeys",
        title: "Toggle whether Alt workspace shortcuts are handled by the app or shell",
        category: "Settings",
        action: () => {
          setOpts({ workspaceAltKeys: !useThemeStore.getState().opts.workspaceAltKeys });
        },
      },
      {
        id: "toggle_dock",
        title: "Toggle dock auto-hide",
        category: "Settings",
        action: () => {
          setOpts({ dockAutoHide: !useThemeStore.getState().opts.dockAutoHide });
        },
      },
      {
        id: "theme_refresh",
        title: "Extract colors from the desktop wallpaper again",
        category: "Theme",
        action: () => {
          refresh();
        },
      },
      {
        id: "term_more_transparent",
        title: "Make terminal background more transparent",
        category: "Theme",
        shortcut: "Ctrl+Shift+[",
        action: () => {
          stepTermOpacity(-0.05);
        },
      },
      {
        id: "term_less_transparent",
        title: "Make terminal background more opaque",
        category: "Theme",
        shortcut: "Ctrl+Shift+]",
        action: () => {
          stepTermOpacity(+0.05);
        },
      },
      {
        id: "term_opacity_solid",
        title: "Set terminal background to fully opaque",
        category: "Theme",
        action: () => {
          setOpts({ termOpacity: 1 });
        },
      },
      {
        id: "term_opacity_glass",
        title: "Set terminal background to light glass (40%)",
        category: "Theme",
        action: () => {
          setOpts({ termOpacity: 0.4 });
        },
      },
      {
        id: "term_opacity_default",
        title: "Set terminal background to default opacity (60%)",
        category: "Theme",
        action: () => {
          setOpts({ termOpacity: 0.6 });
        },
      },
      {
        id: "theme_tonal",
        title: "Use Material 3 TonalSpot color scheme (recommended)",
        category: "Theme",
        action: () => {
          setOpts({ scheme: "TonalSpot" });
        },
      },
      {
        id: "theme_vibrant",
        title: "Use Material 3 Vibrant color scheme",
        category: "Theme",
        action: () => {
          setOpts({ scheme: "Vibrant" });
        },
      },
      {
        id: "theme_expressive",
        title: "Use Material 3 Expressive color scheme",
        category: "Theme",
        action: () => {
          setOpts({ scheme: "Expressive" });
        },
      },
      {
        id: "theme_neutral",
        title: "Use Material 3 Neutral color scheme",
        category: "Theme",
        action: () => {
          setOpts({ scheme: "Neutral" });
        },
      },
    ],
    [
      snapPanel,
      remove,
      move,
      createPanel,
      focusSelectedPanelInput,
      refresh,
      setOpts,
      stepTermOpacity,
      duplicate,
      openSettings,
      openSystem,
    ],
  );

  // Dock theo lối widget bar của Wave Term: mỗi ô là một loại panel mở được, không phải
  // một thao tác layout. Hai nút "chia dọc / chia ngang" cũ đã chuyển lên góc trên của
  // từng block — chia là việc của *một* panel cụ thể, để dưới dock thì không rõ chia cái nào.
  const dockItems: DockItem[] = useMemo(
    () => [
      {
        id: "terminal",
        label: "Terminal",
        accent: 1,
        onClick: () => createPanel({ type: "terminal" }),
        icon: <Terminal size={19} />,
      },
      {
        id: "files",
        label: "Files",
        accent: 2,
        onClick: () => createPanel({ type: "explorer" }),
        icon: <Folder size={19} />,
      },
      {
        id: "web",
        label: "Web",
        accent: 3,
        onClick: () => createPanel({ type: "web" }),
        icon: <Globe size={19} />,
      },
      {
        id: "settings",
        label: "Settings (Ctrl+,)",
        accent: 4,
        onClick: openSettings,
        icon: <Settings size={19} />,
      },
      {
        id: "system",
        label: "System",
        accent: 5,
        onClick: openSystem,
        icon: <MonitorCog size={19} />,
      },
      {
        id: "ai",
        label: "AI Agent",
        accent: 6,
        onClick: () => createPanel({ type: "ai" }),
        icon: <Sparkles size={19} />,
      },
    ],
    [createPanel, openSettings, openSystem],
  );

  const handleAppMouseDown = useCallback((e: React.MouseEvent) => {
    if (e.button !== 0) return;
    const target = e.target as HTMLElement;
    if (
      target.classList.contains("canvas") ||
      target.classList.contains("tiles") ||
      target.classList.contains("empty-workspace") ||
      target.classList.contains("empty-card") ||
      target.classList.contains("app-wallpaper-bg") ||
      target.classList.contains("app")
    ) {
      if (
        target.closest(
          "button, input, textarea, .panel, .dock, .titlebar, .command-palette"
        )
      ) {
        return;
      }
      try {
        getCurrentWindow()?.startDragging().catch(() => {});
      } catch {}
    }
  }, []);

  return (
    <div
      className={
        "app" +
        (isFullscreen ? " is-fullscreen" : "") +
        // Fullscreen thật (Alt+Enter/F11) không còn viền cửa sổ để bám vào — ép luôn kiểu
        // tự-ẩn-rê-chuột-hiện-lại cho titlebar/dock bất kể cài đặt thường, chứ không
        // `display: none` khiến chúng biến mất hẳn không cách nào gọi lại.
        ((opts.dockAutoHide || isFullscreen) && tree ? " dock-auto" : "") +
        (opts.dockAntiOcclusion !== false ? " dock-anti-occlusion" : "") +
        ((opts.navAutoHide || isFullscreen) && tree ? " nav-auto" : "") +
        (navKeyboardReveal ? " nav-keyboard-reveal" : "") +
        (opts.blurEffects === false ? " effects-off" : "") +
        (windowBlurred ? " window-blurred" : "") +
        // Bề mặt phẳng là một lớp override cuối `App.css`, không phải một bộ CSS thứ hai:
        // nó chỉ tắt blur, bóng và độ trong, còn hình khối vẫn của bản gốc.
        (opts.surfaceStyle === "flat" ? " surface-flat" : "") +
        (backgroundMode !== "solid" ? " has-unified-bg" : "")
      }
      data-tauri-drag-region
      onMouseDown={handleAppMouseDown}
    >
      <BackgroundLayer />

      {/* Bề mặt phẳng thì không có gì nằm sau panel để mà nhìn xuyên — vẽ ảnh nền lúc đó
          chỉ là bắt GPU tô một tấm 4K rồi che kín nó lại. */}
      {wallpaper && opts.surfaceStyle !== "flat" && backgroundMode === "solid" && (
        <div
          className="app-wallpaper-bg"
          data-tauri-drag-region
          style={{ backgroundImage: `url(${convertFileSrc(wallpaper)})` }}
        />
      )}

      <WorkspaceTitlebar />

      <main className="canvas" data-tauri-drag-region>
        <Tiles theme={xterm} />
      </main>

      <Dock items={dockItems} autoHide={!!tree && (opts.dockAutoHide || isFullscreen)} />

      <CommandPalette
        isOpen={paletteOpen}
        onClose={() => setPaletteOpen(false)}
        commands={commands}
      />

      {settingsOpen && (
        <Suspense fallback={null}>
          <SettingsModal onClose={() => setSettingsOpen(false)} />
        </Suspense>
      )}

      {/* Nói thẳng khi màu đang chạy dự phòng, thay vì để người dùng đoán vì sao xấu. */}
      {source === "fallback" && opts.colorSource === "wallpaper" && (
        <div className="notice" ref={shellFloatRef}>Couldn't read the wallpaper — using fallback colors</div>
      )}
    </div>
  );
}

/**
 * Cô lập Titlebar khỏi thay đổi tỉ lệ cây layout (`tree`/`ratio`) khi kéo thanh chia:
 * chỉ re-render khi danh sách id/tên workspace hoặc `activeWorkspaceId` thật sự đổi.
 */
const WorkspaceTitlebar = memo(function WorkspaceTitlebar() {
  const activeWorkspaceId = useSessions((s) => s.activeWorkspaceId);
  const switchWorkspace = useSessions((s) => s.switchWorkspace);
  const addWorkspace = useSessions((s) => s.addWorkspace);
  const removeWorkspace = useSessions((s) => s.removeWorkspace);
  const tabSignature = useSessions((s) =>
    s.workspaces.map((w) => `${w.id}\u0000${w.name}`).join("\u0001"),
  );
  const tabs: WorkspaceTab[] = useMemo(
    () =>
      useSessions.getState().workspaces.map((w) => ({
        id: w.id,
        name: w.name,
      })),
    [tabSignature],
  );

  return (
    <Titlebar
      tabs={tabs}
      activeTab={activeWorkspaceId}
      onSelectTab={switchWorkspace}
      onAddTab={() =>
        addWorkspace(
          undefined,
          "__TAURI_INTERNALS__" in window ? undefined : { type: "explorer" },
        )
      }
      onCloseTab={removeWorkspace}
    />
  );
});
