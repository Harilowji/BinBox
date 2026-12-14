import { useLayoutEffect, useRef, useState } from "react";

/**
 * Đo bề ngang thật của một phần tử.
 *
 * Cần đo bằng JS chứ không chỉ `@container`: thu hẹp panel không được phép làm nút
 * *biến mất* — nút phải dồn vào menu tràn, mà menu tràn thì phải biết lúc nào cần dựng.
 * CSS thuần chỉ giấu được, không gom được.
 */
export function usePanelWidth<T extends HTMLElement>() {
  const ref = useRef<T>(null);
  const [width, setWidth] = useState(0);

  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    let frame: number | null = null;
    const read = () => {
      frame = null;
      const w = el.getBoundingClientRect().width;
      setWidth((prev) => (Math.abs(prev - w) < 0.5 ? prev : w));
    };
    const scheduleRead = () => {
      if (frame === null) frame = window.requestAnimationFrame(read);
    };
    read();
    const ro = new ResizeObserver(scheduleRead);
    ro.observe(el);
    return () => {
      ro.disconnect();
      if (frame !== null) window.cancelAnimationFrame(frame);
    };
  }, []);

  return { ref, width };
}
