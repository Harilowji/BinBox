import { useEffect, useRef } from "react";
import { PhysicalPosition, PhysicalSize } from "@tauri-apps/api/dpi";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { WebviewWindow } from "@tauri-apps/api/webviewWindow";
import {
  attachNativeBrowser,
  setNativeShape,
  supportsNativeBrowser,
  surfaceLabel,
  type SurfaceHole,
} from "./nativeBrowser";
import { shellFloatRects, subscribeShellFloats } from "./surfaceVisibility";
import { useSessions } from "../store/sessions";

type Props = {
  panelKey: string;
  /** URL nạp lúc tạo cửa sổ. Đổi URL sau đó đi qua `browser_navigate`, không dựng lại. */
  initialUrl: string;
  /** True khi có modal/palette/menu của BinBox đang mở, hoặc panel không nằm trong workspace hiện tại. */
  hidden?: boolean;
  onReady: (label: string) => void;
  onError: (message: string) => void;
  /** Người dùng bấm vào trang: overlay giành focus, panel tương ứng phải sáng lên. */
  onFocus: () => void;
};

/** Một panelKey chỉ được sở hữu một cửa sổ. StrictMode dựng effect hai lần, HMR còn tệ hơn. */
const surfaceLeases = new Map<string, symbol>();

export { supportsNativeBrowser };

type Bounds = { x: number; y: number; w: number; h: number };

const sameBounds = (a: Bounds | null, b: Bounds) =>
  a !== null && a.x === b.x && a.y === b.y && a.w === b.w && a.h === b.h;

const sameHoles = (a: SurfaceHole[] | null, b: SurfaceHole[]) =>
  a !== null &&
  a.length === b.length &&
  a.every((hole, i) => {
    const other = b[i];
    return (
      hole.x === other.x &&
      hole.y === other.y &&
      hole.w === other.w &&
      hole.h === other.h &&
      hole.radius === other.radius
    );
  });

/** Bán kính bo góc của panel, đọc từ chính token CSS để hai bên không lệch nhau khi theme đổi. */
function panelCornerRadius() {
  const raw = getComputedStyle(document.documentElement).getPropertyValue("--r-panel");
  const parsed = Number.parseFloat(raw);
  // Trừ 1px viền panel: vùng nội dung nằm *bên trong* viền nên bo hẹp hơn đúng chừng đó.
  return Math.max(0, (Number.isFinite(parsed) ? parsed : 18) - 1);
}

/** Số khung hình đứng yên liên tiếp trước khi tạm nghỉ vòng đo rAF để trả CPU về 0%. */
const IDLE_SETTLE_FRAMES = 20;

/**
 * Tauri's child-Webview API still maps to Window::add_child, which is broken on our
 * current Windows/Tauri stack. This uses a borderless owned WebviewWindow instead and
 * pins it to this DOM slot.
 */
export function NativeBrowserSurface({
  panelKey,
  initialUrl,
  hidden = false,
  onReady,
  onError,
  onFocus,
}: Props) {
  const slotRef = useRef<HTMLDivElement>(null);
  const readyRef = useRef(onReady);
  const errorRef = useRef(onError);
  const focusRef = useRef(onFocus);
  const urlRef = useRef(initialUrl);
  const hiddenRef = useRef(hidden);
  const wakeRef = useRef<(() => void) | null>(null);

  readyRef.current = onReady;
  errorRef.current = onError;
  focusRef.current = onFocus;
  urlRef.current = initialUrl;
  hiddenRef.current = hidden;

  useEffect(() => {
    wakeRef.current?.();
  }, [hidden]);

  useEffect(() => {
    if (!supportsNativeBrowser()) return;

    const label = surfaceLabel(panelKey);
    const lease = Symbol(label);
    const mainWindow = getCurrentWindow();
    const unlisteners: Array<() => void> = [];
    let browserWindow: WebviewWindow | null = null;
    let frame: number | null = null;
    let disposed = false;
    let created = false;
    let shown = false;
    let announced = false;
    let applying = false;
    let idleFrames = 0;

    let origin: { x: number; y: number } | null = null;
    let scale = 1;
    let applied: Bounds | null = null;
    let appliedHidden: boolean | null = null;
    let appliedHoles: SurfaceHole[] | null = null;

    surfaceLeases.set(label, lease);
    const ownsLease = () => !disposed && surfaceLeases.get(label) === lease;

    const measureHoles = (rect: DOMRect): SurfaceHole[] => {
      const holes: SurfaceHole[] = [];
      for (const float of shellFloatRects()) {
        const left = Math.max(rect.left, float.left);
        const top = Math.max(rect.top, float.top);
        const right = Math.min(rect.right, float.right);
        const bottom = Math.min(rect.bottom, float.bottom);
        if (right - left < 1 || bottom - top < 1) continue;

        const cssRadius = typeof float.cornerRadius === "number" ? float.cornerRadius : 0;
        holes.push({
          x: Math.floor((float.left - rect.left) * scale),
          y: Math.floor((float.top - rect.top) * scale),
          w: Math.ceil(float.width * scale),
          h: Math.ceil(float.height * scale),
          radius: Math.round(cssRadius * scale),
        });
      }
      return holes;
    };

    const measure = (): { bounds: Bounds; visible: boolean; holes: SurfaceHole[] } | null => {
      if (!origin || !slotRef.current) return null;
      const rect = slotRef.current.getBoundingClientRect();
      const visible = !hiddenRef.current && !document.hidden && rect.width >= 1 && rect.height >= 1;
      const bounds: Bounds = {
        x: Math.round(origin.x + rect.left * scale),
        y: Math.round(origin.y + rect.top * scale),
        w: Math.max(1, Math.round(rect.width * scale)),
        h: Math.max(1, Math.round(rect.height * scale)),
      };
      return {
        bounds,
        visible,
        // Không gọi getComputedStyle/querySelectorAll cho lỗ khoét khi overlay đang ẩn.
        holes: visible ? measureHoles(rect) : [],
      };
    };

    const apply = async (bounds: Bounds, visible: boolean, holes: SurfaceHole[]) => {
      if (applying || !ownsLease() || !created || !browserWindow) return;
      applying = true;
      try {
        if (!visible) {
          if (shown) {
            shown = false;
            await browserWindow.hide();
          }
          appliedHidden = true;
          if (!announced) {
            announced = true;
            readyRef.current(label);
          }
          return;
        }

        const resized = applied === null || applied.w !== bounds.w || applied.h !== bounds.h;
        if (!applied || applied.x !== bounds.x || applied.y !== bounds.y) {
          await browserWindow.setPosition(new PhysicalPosition(bounds.x, bounds.y));
        }
        if (resized) {
          await browserWindow.setSize(new PhysicalSize(bounds.w, bounds.h));
        }
        if (resized || !sameHoles(appliedHoles, holes)) {
          await setNativeShape(
            label,
            Math.round(panelCornerRadius() * scale),
            holes,
          ).catch(() => {});
          appliedHoles = holes;
        }
        applied = bounds;
        appliedHidden = false;
        if (!shown) {
          shown = true;
          await browserWindow.show();
        }
        if (!announced) {
          announced = true;
          readyRef.current(label);
        }
      } catch (error) {
        if (ownsLease()) errorRef.current(String(error));
      } finally {
        applying = false;
      }
    };

    /**
     * Đồng bộ vị trí/lỗ khoét theo nhu cầu: chạy rAF mượt trong lúc layout, cửa sổ hoặc
     * dock/titlebar đang trượt, rồi tự dừng sau `IDLE_SETTLE_FRAMES` khung hình đứng yên
     * (và dừng ngay khi ẩn/thu nhỏ) để CPU idle về 0%.
     */
    const tick = () => {
      frame = null;
      if (!ownsLease()) return;
      if (!created) {
        // Đợi cửa sổ hoàn tất khởi tạo rồi dừng nếu đã dispose.
        if (idleFrames < IDLE_SETTLE_FRAMES) {
          idleFrames += 1;
          frame = requestAnimationFrame(tick);
        }
        return;
      }
      if (document.hidden || (hiddenRef.current && appliedHidden === true)) {
        return;
      }
      if (applying) {
        frame = requestAnimationFrame(tick);
        return;
      }
      const next = measure();
      if (!next) {
        if (idleFrames < IDLE_SETTLE_FRAMES) {
          idleFrames += 1;
          frame = requestAnimationFrame(tick);
        }
        return;
      }
      const unchanged =
        next.visible === !appliedHidden &&
        sameBounds(applied, next.bounds) &&
        sameHoles(appliedHoles, next.holes);

      if (unchanged) {
        idleFrames += 1;
        if (idleFrames < IDLE_SETTLE_FRAMES) {
          frame = requestAnimationFrame(tick);
        }
        return;
      }

      idleFrames = 0;
      void apply(next.bounds, next.visible, next.holes);
      frame = requestAnimationFrame(tick);
    };

    const wake = () => {
      if (!ownsLease()) return;
      idleFrames = 0;
      if (frame === null) {
        frame = requestAnimationFrame(tick);
      }
    };
    wakeRef.current = wake;

    const refreshWindowGeometry = async () => {
      try {
        const [position, factor] = await Promise.all([
          mainWindow.innerPosition(),
          mainWindow.scaleFactor(),
        ]);
        if (!ownsLease()) return;
        origin = { x: position.x, y: position.y };
        scale = factor;
        applied = null;
        wake();
      } catch (error) {
        if (ownsLease()) errorRef.current(String(error));
      }
    };

    const ro = slotRef.current ? new ResizeObserver(wake) : null;
    if (ro && slotRef.current) ro.observe(slotRef.current);

    const unsubSessions = useSessions.subscribe((next, prev) => {
      if (
        next.tree !== prev.tree ||
        next.activeWorkspaceId !== prev.activeWorkspaceId ||
        next.drag !== prev.drag
      ) {
        wake();
      }
    });
    const unsubFloats = subscribeShellFloats(wake);

    // Đánh thức vòng đo khi dock/titlebar chuyển động (hover/transition) hoặc tab đổi visibility.
    const onFloatActivity = (e: Event) => {
      const target = e.target as HTMLElement | null;
      if (target?.closest?.(".dock-wrap, .titlebar, .notice")) wake();
    };
    const onVisibility = () => wake();
    document.addEventListener("pointerover", onFloatActivity, true);
    document.addEventListener("pointerout", onFloatActivity, true);
    document.addEventListener("transitionrun", onFloatActivity, true);
    document.addEventListener("transitionend", onFloatActivity, true);
    document.addEventListener("visibilitychange", onVisibility);
    window.addEventListener("resize", wake);

    const start = async () => {
      const registerUnlisten = (fn: () => void) => {
        if (!ownsLease()) {
          try {
            fn();
          } catch {
            /* ignore cleanup on disposed window */
          }
          return false;
        }
        unlisteners.push(fn);
        return true;
      };

      try {
        await refreshWindowGeometry();
        if (!ownsLease()) return;

        const stale = await WebviewWindow.getByLabel(label);
        if (!ownsLease()) return;
        if (stale) await stale.close();
        if (!ownsLease()) return;

        const nextWindow = new WebviewWindow(label, {
          url: urlRef.current,
          parent: mainWindow,
          title: "BinBox Browser",
          width: 1,
          height: 1,
          x: 0,
          y: 0,
          visible: false,
          focus: false,
          decorations: false,
          resizable: false,
          shadow: false,
          skipTaskbar: true,
        });
        browserWindow = nextWindow;

        // KHÔNG đẩy `tauri://created` vào `unlisteners`: nếu panel unmount trong lúc Rust
        // đang tạo WebviewWindow bất đồng bộ, callback one-shot này BẮT BUỘC phải sống
        // tới khi nhận sự kiện để đóng cửa sổ vừa tạo, tránh rò rỉ process msedgewebview2.
        await nextWindow.once("tauri://created", () => {
          if (!ownsLease()) {
            void nextWindow.close().catch(() => {});
            return;
          }
          created = true;
          void attachNativeBrowser(label).catch((error) => {
            if (ownsLease()) errorRef.current(String(error));
          });
          if (hiddenRef.current && !announced) {
            announced = true;
            readyRef.current(label);
          }
          wake();
        });
        if (!ownsLease()) {
          void nextWindow.close().catch(() => {});
          return;
        }

        const offError = await nextWindow.once<unknown>("tauri://error", (event) => {
          if (ownsLease()) errorRef.current(String(event.payload));
        });
        if (!registerUnlisten(offError)) return;

        const [offMoved, offResized, offScale, offFocus] = await Promise.all([
          mainWindow.onMoved(() => {
            if (ownsLease()) void refreshWindowGeometry();
          }),
          mainWindow.onResized(() => {
            if (ownsLease()) void refreshWindowGeometry();
          }),
          mainWindow.onScaleChanged(() => {
            if (ownsLease()) void refreshWindowGeometry();
          }),
          nextWindow.onFocusChanged(({ payload: focused }) => {
            if (focused && ownsLease()) focusRef.current();
          }),
        ]);
        for (const fn of [offMoved, offResized, offScale, offFocus]) {
          registerUnlisten(fn);
        }
      } catch (error) {
        if (!ownsLease() && browserWindow) {
          void browserWindow.close().catch(() => {});
        } else if (ownsLease()) {
          errorRef.current(String(error));
        }
      }
    };

    void start();
    wake();

    return () => {
      disposed = true;
      wakeRef.current = null;
      if (surfaceLeases.get(label) === lease) surfaceLeases.delete(label);
      if (frame !== null) cancelAnimationFrame(frame);
      ro?.disconnect();
      unsubSessions();
      unsubFloats();
      document.removeEventListener("pointerover", onFloatActivity, true);
      document.removeEventListener("pointerout", onFloatActivity, true);
      document.removeEventListener("transitionrun", onFloatActivity, true);
      document.removeEventListener("transitionend", onFloatActivity, true);
      document.removeEventListener("visibilitychange", onVisibility);
      window.removeEventListener("resize", wake);
      for (const unlisten of unlisteners) unlisten();
      if (browserWindow) void browserWindow.close().catch(() => {});
    };
  }, [panelKey]);

  return (
    <div
      ref={slotRef}
      data-native-browser={panelKey}
      aria-hidden="true"
      style={{ position: "absolute", inset: 0 }}
    />
  );
}
