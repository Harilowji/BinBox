import { listen, type EventCallback, type UnlistenFn } from "@tauri-apps/api/event";

/**
 * Wraps an async listener registration (Tauri `listen()`, `once()`, `onDragDropEvent()`, etc.)
 * so that if cleanup runs before the Promise resolves (e.g. fast workspace switch, pane close,
 * or React StrictMode double-mount), the resolved `UnlistenFn` is called immediately and no
 * duplicate listener leaks.
 */
export function safeSubscribe(
  register: (isDisposed: () => boolean) => Promise<UnlistenFn>,
): () => void {
  let disposed = false;
  let unlisten: UnlistenFn | null = null;

  try {
    register(() => disposed)
      .then((fn) => {
        if (disposed) {
          try {
            fn();
          } catch {
            /* ignore cleanup errors on already-closed webview */
          }
        } else {
          unlisten = fn;
        }
      })
      .catch(() => {
        /* ignore when Tauri IPC is unavailable (e.g. Vite browser preview) */
      });
  } catch {
    /* ignore synchronous errors when Tauri bridge is absent */
  }

  return () => {
    if (disposed) return;
    disposed = true;
    const fn = unlisten;
    unlisten = null;
    if (fn) {
      try {
        fn();
      } catch {
        /* ignore cleanup errors */
      }
    }
  };
}

/**
 * Race-free wrapper around Tauri's `listen()`. Automatically drops callbacks and unsubscribes
 * if cleanup runs before `listen()` resolves.
 */
export function safeListen<T>(event: string, handler: EventCallback<T>): () => void {
  return safeSubscribe((isDisposed) =>
    listen<T>(event, (ev) => {
      if (!isDisposed()) handler(ev);
    }),
  );
}
