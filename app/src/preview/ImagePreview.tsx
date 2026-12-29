import { useEffect, useMemo, useState } from "react";
import { convertFileSrc } from "@tauri-apps/api/core";

type Props = {
  path: string;
  rev?: number;
  onDimensions?: (dim: { width: number; height: number }) => void;
};

export function ImagePreview({ path, rev = 0, onDimensions }: Props) {
  const [error, setError] = useState<string | null>(null);

  const src = useMemo(() => {
    try {
      const base = convertFileSrc(path);
      return rev > 0 ? `${base}${base.includes("?") ? "&" : "?"}v=${rev}` : base;
    } catch {
      return "";
    }
  }, [path, rev]);

  useEffect(() => {
    setError(src ? null : "Invalid image path");
  }, [src]);

  if (error || !src) {
    return <div className="pv-err">Could not load image: {error || "Unavailable"}</div>;
  }

  return (
    <div className="pv-image-container">
      <img
        src={src}
        alt={path}
        className="pv-img"
        decoding="async"
        onLoad={(e) => {
          const img = e.currentTarget;
          onDimensions?.({ width: img.naturalWidth, height: img.naturalHeight });
        }}
        onError={() => setError("Image decoding error")}
      />
    </div>
  );
}
