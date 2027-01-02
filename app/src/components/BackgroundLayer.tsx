import { useEffect, useRef } from "react";
import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { useBackgroundStore, type WeWallpaperInfo } from "../store/settings";
import { setCustomWallpaper, useDesktopWallpaper, useThemeStore } from "../theme/useTheme";
import { safeListen } from "../utils/safeListen";

export function BackgroundLayer() {
  const {
    background,
    weInfo,
    setWeInfo,
    setWeConnected,
    setWeError,
  } = useBackgroundStore();

  const { mode, customImagePath, dimOpacity, blurRadius, weSyncColors } = background;
  const videoRef = useRef<HTMLVideoElement>(null);

  // 1. Quản lý vòng đời (Conditional Lifecycle) của backend Wallpaper Engine
  useEffect(() => {
    let cancelled = false;
    const unlisteners: UnlistenFn[] = [];

    if (mode === "wallpaper_engine") {
      if (!("__TAURI_INTERNALS__" in window)) {
        setWeConnected(false);
        setWeError("Wallpaper Engine requires the desktop runtime.");
        return;
      }

      // Đợi đăng ký xong cả hai listener TRƯỚC khi gọi `we_set_active(true)` để không bỏ lỡ
      // sự kiện phát sóng ban đầu.
      void (async () => {
        try {
          const [offPalette, offChange] = await Promise.all([
            listen<WeWallpaperInfo>("tauri://wallpaper-palette-updated", (event) => {
              if (cancelled) return;
              setWeInfo(event.payload);
              setWeConnected(true);
              setWeError(null);
            }),
            listen<WeWallpaperInfo | null>("wallpaper-engine:changed", (event) => {
              if (cancelled) return;
              const next = event.payload ?? null;
              setWeInfo(next);
              setWeConnected(next !== null);
              if (next) setWeError(null);
            }),
          ]);
          if (cancelled) {
            offPalette();
            offChange();
            return;
          }
          unlisteners.push(offPalette, offChange);

          await invoke("we_set_active", { active: true });
          if (cancelled) return;
          setWeConnected(true);
          setWeError(null);
        } catch (err) {
          if (cancelled) return;
          setWeConnected(false);
          setWeError(String(err));
        }
      })();
    } else {
      // Hủy tiến trình giám sát trong Rust ngay lập tức để duy trì 0.0% CPU
      if ("__TAURI_INTERNALS__" in window) {
        invoke("we_set_active", { active: false }).catch(() => {});
      }
      // Nếu rời Wallpaper Engine và wallpaperPath còn trỏ vào cache WE thì khôi phục về mặc định.
      const currentWp = useThemeStore.getState().opts.wallpaperPath;
      if (currentWp && /we_cache/i.test(currentWp)) {
        void useDesktopWallpaper();
      }
    }

    return () => {
      cancelled = true;
      for (const unlisten of unlisteners) {
        try {
          unlisten();
        } catch {}
      }
      if (mode === "wallpaper_engine" && "__TAURI_INTERNALS__" in window) {
        invoke("we_set_active", { active: false }).catch(() => {});
      }
    };
  }, [mode, setWeInfo, setWeConnected, setWeError]);

  useEffect(() => {
    if (mode !== "wallpaper_engine" || !weSyncColors || !weInfo) return;
    const thumb = weInfo.thumbnail_path || (!weInfo.is_video ? weInfo.media_path : null);
    if (thumb) {
      void setCustomWallpaper(thumb, true);
    }
  }, [mode, weSyncColors, weInfo]);

  // 2. Gắn hook kiểm tra cửa sổ: Tự động pause video khi mất focus / minimize
  useEffect(() => {
    if (mode !== "wallpaper_engine" || !weInfo?.is_video) {
      return;
    }

    let cancelled = false;
    if (document.hidden || !document.hasFocus()) {
      videoRef.current?.pause();
    }
    const handleFocus = () => {
      if (cancelled) return;
      videoRef.current?.play().catch(() => {});
    };

    const handleBlur = () => {
      if (cancelled) return;
      videoRef.current?.pause();
    };

    const handleVisibility = () => {
      if (cancelled) return;
      if (document.hidden) {
        videoRef.current?.pause();
      } else {
        videoRef.current?.play().catch(() => {});
      }
    };

    window.addEventListener("focus", handleFocus);
    window.addEventListener("blur", handleBlur);
    document.addEventListener("visibilitychange", handleVisibility);

    const disposeFocus = safeListen("tauri://focus", handleFocus);
    const disposeBlur = safeListen("tauri://blur", handleBlur);

    return () => {
      cancelled = true;
      window.removeEventListener("focus", handleFocus);
      window.removeEventListener("blur", handleBlur);
      document.removeEventListener("visibilitychange", handleVisibility);
      disposeFocus();
      disposeBlur();
    };
  }, [mode, weInfo?.is_video]);

  // Chế độ 'solid' không render media nào để duy trì 0.0% GPU
  if (mode === "solid") {
    return null;
  }

  return (
    <div
      className="unified-bg-container"
      data-tauri-drag-region
      style={
        {
          position: "fixed",
          inset: 0,
          zIndex: -1,
          pointerEvents: "none",
          overflow: "hidden",
          "--bg-dim-opacity": dimOpacity,
          "--bg-blur-radius": `${blurRadius}px`,
        } as React.CSSProperties
      }
    >
      {/* 1. Ảnh tĩnh tùy chọn (Custom Image) */}
      {mode === "custom_image" && customImagePath && (
        <img
          src={convertFileSrc(customImagePath)}
          alt=""
          className="unified-bg-media"
          style={{
            position: "absolute",
            inset: 0,
            width: "100%",
            height: "100%",
            objectFit: "cover",
            filter: blurRadius > 0 ? `blur(${blurRadius}px)` : "none",
            transform: blurRadius > 0 ? "scale(1.05)" : "none",
          }}
        />
      )}

      {/* 2. Wallpaper Engine (Video hoặc Scene Image) */}
      {mode === "wallpaper_engine" && weInfo?.media_path && (
        weInfo.is_video ? (
          <video
            ref={videoRef}
            src={convertFileSrc(weInfo.media_path)}
            autoPlay
            loop
            muted
            playsInline
            className="unified-bg-media"
            style={{
              position: "absolute",
              inset: 0,
              width: "100%",
              height: "100%",
              objectFit: "cover",
              filter: blurRadius > 0 ? `blur(${blurRadius}px)` : "none",
              transform: blurRadius > 0 ? "scale(1.05)" : "none",
            }}
          />
        ) : (
          <img
            src={convertFileSrc(weInfo.media_path)}
            alt={weInfo.title || ""}
            className="unified-bg-media"
            style={{
              position: "absolute",
              inset: 0,
              width: "100%",
              height: "100%",
              objectFit: "cover",
              filter: blurRadius > 0 ? `blur(${blurRadius}px)` : "none",
              transform: blurRadius > 0 ? "scale(1.05)" : "none",
            }}
          />
        )
      )}

      {/* Lớp phủ tối (Dim Overlay) và làm mờ (Blur) */}
      {dimOpacity > 0 && (
        <div
          className="unified-bg-overlay"
          style={{
            position: "absolute",
            inset: 0,
            backgroundColor: `rgba(10, 10, 10, ${dimOpacity})`,
          }}
        />
      )}
    </div>
  );
}
