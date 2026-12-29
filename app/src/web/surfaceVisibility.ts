import { useSyncExternalStore } from "react";

/**
 * Cửa sổ overlay có main window làm owner nên Windows **luôn** vẽ nó trên main window.
 * `z-index` của CSS không với tới đó: modal/menu của BinBox sẽ nằm dưới trang web nếu ta chỉ
 * xếp lớp trong DOM. Cách duy nhất là `hide()` cửa sổ đó khi shell cần che.
 *
 * Hỗ trợ cả tên cố định (`setSurfaceBlocker`) lẫn token tham chiếu (`acquireSurfaceBlocker`)
 * cho các popup mở đồng thời như `ContextMenu` và `PanelHeader` overflow menu.
 */
export type SurfaceBlocker = "palette" | "settings" | "modal" | "context-menu" | "panel-menu";

const blockers = new Set<string>();
const listeners = new Set<() => void>();

function notifyBlockers() {
  for (const listener of listeners) listener();
}

export function setSurfaceBlocker(reason: SurfaceBlocker, active: boolean) {
  const had = blockers.has(reason);
  if (had === active) return;
  if (active) blockers.add(reason);
  else blockers.delete(reason);
  notifyBlockers();
}

let blockerSeq = 0;

/** Cấp một blocker token riêng; gọi hàm trả về để nhả ra khi popup/menu đóng. */
export function acquireSurfaceBlocker(prefix = "overlay"): () => void {
  const token = `${prefix}:${++blockerSeq}`;
  blockers.add(token);
  notifyBlockers();
  let released = false;
  return () => {
    if (released) return;
    released = true;
    if (blockers.delete(token)) notifyBlockers();
  };
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

const isBlocked = () => blockers.size > 0;

export function useSurfaceBlocked() {
  return useSyncExternalStore(subscribe, isBlocked, isBlocked);
}

/**
 * Những "hòn đảo" UI nổi trên canvas: dock ở đáy, thanh trên khi nó tự ẩn, thông báo nổi.
 *
 * Chúng không đáng để giấu cả trang web đi như modal — chúng nhỏ, và người dùng vẫn muốn
 * thấy trang trong lúc với tay xuống dock. Cách đúng với một cửa sổ native là **khoét lỗ**:
 * overlay bị cắt đi đúng vùng của hòn đảo, nên đảo lộ ra và bấm được.
 */
const floats = new Set<HTMLElement>();
const floatListeners = new Set<() => void>();

export function notifyShellFloatsChanged() {
  for (const listener of floatListeners) listener();
}

export function subscribeShellFloats(listener: () => void): () => void {
  floatListeners.add(listener);
  return () => {
    floatListeners.delete(listener);
  };
}

/** Ref callback dùng thẳng trên phần tử: `<nav ref={shellFloatRef}>`. */
export function shellFloatRef(el: HTMLElement | null) {
  if (!el) return;
  floats.add(el);
  notifyShellFloatsChanged();
  return () => {
    floats.delete(el);
    notifyShellFloatsChanged();
  };
}

export type ShellFloatRect = DOMRect & { cornerRadius?: number };

function parseCornerRadius(style: CSSStyleDeclaration, rect: DOMRect): number {
  const raw = Number.parseFloat(style.borderTopLeftRadius);
  if (!Number.isFinite(raw) || raw <= 0) return 0;
  return Math.min(raw, Math.min(rect.width, rect.height) * 0.5);
}

/**
 * Vùng của mọi hòn đảo đang thật sự nhìn thấy, theo toạ độ viewport, kèm bán kính bo góc thật.
 */
export function shellFloatRects(): ShellFloatRect[] {
  const rects: ShellFloatRect[] = [];
  for (const el of floats) {
    if (!el.isConnected) {
      floats.delete(el);
      continue;
    }
    const style = getComputedStyle(el);
    if (style.visibility === "hidden" || Number.parseFloat(style.opacity) < 0.05) continue;
    const rect = el.getBoundingClientRect() as ShellFloatRect;
    if (rect.width >= 1 && rect.height >= 1) {
      rect.cornerRadius = parseCornerRadius(style, rect);
      rects.push(rect);
    }

    for (const part of el.querySelectorAll<HTMLElement>("[data-native-float-part]")) {
      const partStyle = getComputedStyle(part);
      if (
        partStyle.visibility === "hidden" ||
        Number.parseFloat(partStyle.opacity) < 0.05 ||
        (part.dataset.nativeFloatPart === "transform" && partStyle.transform === "none")
      ) {
        continue;
      }
      const partRect = part.getBoundingClientRect() as ShellFloatRect;
      if (partRect.width >= 1 && partRect.height >= 1) {
        partRect.cornerRadius = parseCornerRadius(partStyle, partRect);
        rects.push(partRect);
      }
    }
  }
  return rects;
}
