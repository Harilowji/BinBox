import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

/** Trạng thái trang đọc từ WebView2 thật, không phải lịch sử mô phỏng của React. */
export type NativeBrowserState = {
  label: string;
  url: string;
  title: string;
  loading: boolean;
  canGoBack: boolean;
  canGoForward: boolean;
};

export function supportsNativeBrowser() {
  return "__TAURI_INTERNALS__" in window;
}

/** Encode unsafe characters and the escape marker without merging distinct panel keys. */
export function surfaceLabel(panelKey: string) {
  return "browser-" + panelKey.replace(/[^a-zA-Z0-9-]/g, (c) => `_${c.charCodeAt(0).toString(16)}_`);
}

export function attachNativeBrowser(label: string) {
  return invoke<void>("browser_attach", { label });
}

export function navigateNative(label: string, url: string) {
  return invoke<void>("browser_navigate", { label, url });
}

export function reloadNative(label: string) {
  return invoke<void>("browser_reload", { label });
}

export function goNative(label: string, forward: boolean) {
  return invoke<void>("browser_go", { label, forward });
}

export function stopNative(label: string) {
  return invoke<void>("browser_stop", { label });
}

export function readNativeState(label: string) {
  return invoke<NativeBrowserState>("browser_state", { label });
}

export function setNativeMemoryTarget(label: string, low: boolean) {
  return invoke<void>("browser_set_memory_target", { label, low });
}

/** Vùng bị khoét khỏi overlay, pixel vật lý tính từ góc trên trái của chính overlay. */
export type SurfaceHole = { x: number; y: number; w: number; h: number; radius: number };

/**
 * Cắt cửa sổ overlay: bo góc dưới cho khớp tile, khoét chỗ cho dock và thanh trên.
 * Phải gọi lại mỗi lần overlay đổi kích thước hoặc UI nổi của shell dời chỗ.
 */
export function setNativeShape(label: string, radius: number, holes: SurfaceHole[]) {
  return invoke<void>("browser_set_shape", { label, radius, holes });
}

/**
 * Nhãn của mọi overlay Tauri đang mở. Chỉ chạy khi backend được bật bằng
 * `TETHYS_BROWSER_STATS`; dùng để đo lifecycle chứ không phải để điều khiển UI.
 */
export function readNativeSurfaceLabels() {
  return invoke<string[]>("browser_stats");
}

type Subscriber = (state: NativeBrowserState) => void;

const subscribers = new Map<string, Set<Subscriber>>();
let bridge: Promise<() => void> | null = null;

function ensureGlobalListener() {
  if (bridge) return bridge;
  const registration = listen<NativeBrowserState>("browser-state", (event) => {
    if (bridge !== registration) return;
    const state = event.payload;
    const targets = subscribers.get(state?.label ?? "");
    if (!targets) return;
    for (const fn of targets) fn(state);
  });
  bridge = registration;
  void registration.catch(() => {
    if (bridge === registration) bridge = null;
  });
  return registration;
}

/**
 * Một listener duy nhất cho mọi panel, chia theo `label`.
 *
 * Backend emit `browser-state` cho cả app, và một panel vừa đóng vẫn có thể còn event
 * trên đường; lọc theo label ở đây khiến event mồ côi rơi vào hư không thay vì ghi đè
 * chrome của panel khác.
 */
export function subscribeNativeState(label: string, onState: Subscriber, onError: (message: string) => void): () => void {
  let set = subscribers.get(label);
  if (!set) {
    set = new Set();
    subscribers.set(label, set);
  }
  let active = true;
  let received = false;
  const receive = (state: NativeBrowserState) => {
    received = true;
    onState(state);
  };
  set.add(receive);
  // The first page can finish before attachment. Subscribe before reading, and
  // never let a late snapshot replace a newer navigation event.
  void ensureGlobalListener().then(async () => {
    if (!active || received) return;
    const state = await readNativeState(label);
    if (active && !received) receive(state);
  }).catch((error) => {
    if (active && !received) onError(String(error));
  });

  return () => {
    if (!active) return;
    active = false;
    const current = subscribers.get(label)!;
    current.delete(receive);
    if (current.size === 0) subscribers.delete(label);
    if (subscribers.size === 0 && bridge) {
      void bridge.then((detach) => detach()).catch(() => {});
      bridge = null;
    }
  };
}
