import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Code, ExternalLink, Eye, FileDiff, FileText, Image, Pencil, Save } from "lucide-react";
import { invoke } from "@tauri-apps/api/core";
import { safeListen } from "../utils/safeListen";
import { ImagePreview } from "./ImagePreview";
import { MarkdownPreview } from "./MarkdownPreview";
import { DiffPreview } from "./DiffPreview";
import { PanelHeader, type HeadAction } from "../panel/PanelHeader";

type Props = {
  panelKey: string;
  path: string;
  mode?: "auto" | "image" | "markdown" | "diff" | "text";
};

type FileStat = {
  size_bytes: number;
  modified_ms: number;
  is_file: boolean;
};

const MAX_GUTTER_LINES = 5000;

function countLinesFast(text: string): number {
  let count = 1;
  for (let i = 0; i < text.length; i += 1) {
    if (text.charCodeAt(i) === 10) count += 1;
  }
  return count;
}

export function PreviewPanel({ panelKey, path, mode = "auto" }: Props) {
  // `content` lưu chuẩn LF để khớp với `<textarea>`; `fileEolRef` giữ đúng EOL gốc (\r\n hay \n).
  const [content, setContent] = useState<string>("");
  const [editContent, setEditContent] = useState<string>("");
  const [isDirty, setIsDirty] = useState<boolean>(false);
  const isDirtyRef = useRef(false);
  isDirtyRef.current = isDirty;
  const editContentRef = useRef("");
  editContentRef.current = editContent;
  const fileEolRef = useRef<"\r\n" | "\n">("\n");

  const [stat, setStat] = useState<FileStat | null>(null);
  const [dimensions, setDimensions] = useState<{ width: number; height: number } | null>(null);
  const [imageRev, setImageRev] = useState<number>(0);
  const [loading, setLoading] = useState<boolean>(true);
  const [error, setError] = useState<string | null>(null);
  const [viewMode, setViewMode] = useState<"rendered" | "raw" | "edit">("rendered");
  const [saveStatus, setSaveStatus] = useState<"idle" | "saving" | "saved" | "error">("idle");
  const textareaRef = useRef<HTMLTextAreaElement>(null);
  const gutterRef = useRef<HTMLDivElement>(null);
  const mountedRef = useRef(true);
  const currentPathRef = useRef(path);
  currentPathRef.current = path;
  const saveStatusTimerRef = useRef<number | null>(null);
  const focusTimerRef = useRef<number | null>(null);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      if (saveStatusTimerRef.current !== null) window.clearTimeout(saveStatusTimerRef.current);
      if (focusTimerRef.current !== null) window.clearTimeout(focusTimerRef.current);
    };
  }, []);

  const ext = getExtension(path);
  const detectedType = detectType(ext, mode);

  useEffect(() => {
    setContent("");
    setEditContent("");
    editContentRef.current = "";
    fileEolRef.current = "\n";
    setIsDirty(false);
    isDirtyRef.current = false;
    setSaveStatus("idle");
    setDimensions(null);
    setImageRev(0);
    setViewMode(detectedType === "text" ? "raw" : "rendered");
  }, [path, detectedType]);

  useEffect(() => {
    let cancelled = false;
    let requestId = 0;
    let reloadTimer: number | null = null;

    const loadData = (fromWatcher = false) => {
      const currentRequest = ++requestId;
      invoke<FileStat>("fs_stat", { path })
        .then((st) => {
          if (!cancelled && currentRequest === requestId) setStat(st);
        })
        .catch(() => {});

      if (detectedType === "image") {
        setError(null);
        setLoading(false);
        if (fromWatcher) setImageRev((v) => v + 1);
        return;
      }

      invoke<string>("fs_read_text", { path })
        .then((raw) => {
          if (!cancelled && currentRequest === requestId) {
            const withoutBom = raw.charCodeAt(0) === 0xfeff ? raw.slice(1) : raw;
            const hasCrlf = withoutBom.includes("\r\n");
            const normalized = hasCrlf ? withoutBom.replace(/\r\n/g, "\n") : withoutBom;
            fileEolRef.current = hasCrlf ? "\r\n" : "\n";
            setContent(normalized);
            // Chỉ đồng bộ editContent nếu đang ở chế độ edit và không có chỉnh sửa chưa lưu.
            setViewMode((curMode) => {
              if (curMode === "edit" && !isDirtyRef.current) {
                setEditContent(normalized);
                editContentRef.current = normalized;
              }
              return curMode;
            });
            setError(null);
            setLoading(false);
          }
        })
        .catch((err) => {
          if (!cancelled && currentRequest === requestId) {
            setError(String(err));
            setLoading(false);
          }
        });
    };

    setLoading(true);
    setError(null);
    loadData(false);

    invoke("watch_file", { path }).catch(() => {});

    const disposeFileWatch = safeListen<{ path: string }>("preview:file-changed", (event) => {
      if (cancelled) return;
      const changedPath = event.payload.path.toLowerCase().replace(/\\/g, "/");
      const currentPath = path.toLowerCase().replace(/\\/g, "/");
      if (changedPath === currentPath) {
        if (reloadTimer !== null) window.clearTimeout(reloadTimer);
        reloadTimer = window.setTimeout(() => loadData(true), 100);
      }
    });

    return () => {
      cancelled = true;
      if (reloadTimer !== null) window.clearTimeout(reloadTimer);
      invoke("unwatch_file", { path }).catch(() => {});
      disposeFileWatch();
    };
  }, [path, detectedType]);

  const handleOpenExternal = () => {
    invoke("fs_open_external", { path }).catch((e) => {
      console.error("Could not open external app:", e);
    });
  };

  const handleSave = useCallback(() => {
    if (saveStatus === "saving" || loading || Boolean(error) || !isDirty) return;
    const savePath = path;
    const saveNormalized = editContent;
    const diskContent =
      fileEolRef.current === "\r\n" ? saveNormalized.replace(/\n/g, "\r\n") : saveNormalized;
    setSaveStatus("saving");
    invoke("fs_write_text", { path: savePath, content: diskContent, overwrite: true })
      .then(() => {
        if (!mountedRef.current || currentPathRef.current !== savePath) return;
        setContent(saveNormalized);
        // Chỉ xoá cờ dirty nếu người dùng chưa gõ thêm trong lúc fs_write_text đang chạy.
        if (editContentRef.current === saveNormalized) {
          setIsDirty(false);
          isDirtyRef.current = false;
        }
        setSaveStatus("saved");
        if (saveStatusTimerRef.current !== null) window.clearTimeout(saveStatusTimerRef.current);
        saveStatusTimerRef.current = window.setTimeout(() => {
          saveStatusTimerRef.current = null;
          if (mountedRef.current) setSaveStatus("idle");
        }, 2500);
      })
      .catch((err) => {
        console.error("Save error:", err);
        if (!mountedRef.current || currentPathRef.current !== savePath) return;
        setSaveStatus("error");
        if (saveStatusTimerRef.current !== null) window.clearTimeout(saveStatusTimerRef.current);
        saveStatusTimerRef.current = window.setTimeout(() => {
          saveStatusTimerRef.current = null;
          if (mountedRef.current) setSaveStatus("idle");
        }, 3000);
      });
  }, [path, editContent, saveStatus, loading, error, isDirty]);

  const handleTextareaChange = (e: React.ChangeEvent<HTMLTextAreaElement>) => {
    const val = e.target.value;
    setEditContent(val);
    editContentRef.current = val;
    setIsDirty(val !== content);
  };

  const handleKeyDown = (e: React.KeyboardEvent<HTMLTextAreaElement>) => {
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s") {
      e.preventDefault();
      handleSave();
      return;
    }
    if (e.key === "Tab") {
      e.preventDefault();
      const el = e.currentTarget;
      const start = el.selectionStart;
      const end = el.selectionEnd;
      const val = el.value;
      const next = val.substring(0, start) + "  " + val.substring(end);
      setEditContent(next);
      editContentRef.current = next;
      setIsDirty(next !== content);
      requestAnimationFrame(() => {
        if (!mountedRef.current || !el.isConnected) return;
        el.selectionStart = el.selectionEnd = start + 2;
      });
    }
  };

  const basename = path.split(/[/\\]/).pop() ?? path;
  const dirname = path.slice(0, Math.max(0, path.length - basename.length));
  const canEdit = detectedType !== "image" && !loading && !error;

  const actions: HeadAction[] = [];

  if (detectedType !== "image") {
    actions.push({
      id: "save",
      label: isDirty ? "Save changes (Ctrl+S)" : "Saved",
      inline: true,
      active: isDirty,
      disabled: !canEdit || !isDirty || saveStatus === "saving",
      icon: <Save size={12} />,
      onClick: handleSave,
    });

    actions.push({
      id: "edit",
      label: viewMode === "edit" ? "Exit editor" : "Edit file",
      inline: true,
      active: viewMode === "edit",
      disabled: !canEdit,
      icon: viewMode === "edit" ? <Eye size={12} /> : <Pencil size={12} />,
      onClick: () => {
        if (viewMode === "edit") {
          setViewMode(detectedType === "text" ? "raw" : "rendered");
          if (!isDirtyRef.current) {
            setEditContent("");
            editContentRef.current = "";
          }
        } else {
          if (!isDirtyRef.current) {
            setEditContent(content);
            editContentRef.current = content;
          }
          setViewMode("edit");
          if (focusTimerRef.current !== null) window.clearTimeout(focusTimerRef.current);
          focusTimerRef.current = window.setTimeout(() => {
            focusTimerRef.current = null;
            textareaRef.current?.focus();
          }, 50);
        }
      },
    });
  }

  if (detectedType === "markdown" || detectedType === "diff") {
    if (viewMode !== "edit") {
      actions.push({
        id: "raw",
        label: viewMode === "rendered" ? "View raw" : "View rendered",
        inline: true,
        active: viewMode === "raw",
        disabled: loading || Boolean(error),
        icon: <Code size={12} />,
        onClick: () => setViewMode((m) => (m === "rendered" ? "raw" : "rendered")),
      });
    }
  }

  actions.push({
    id: "external",
    label: "Open with external app",
    icon: <ExternalLink size={12} />,
    onClick: handleOpenExternal,
  });

  // Chỉ đếm số dòng khi thực sự ở chế độ edit (không tách mảng O(N) mỗi lần render).
  const lineCount = useMemo(
    () => (viewMode === "edit" ? countLinesFast(editContent) : 0),
    [viewMode, editContent],
  );
  const gutterLines = Math.min(lineCount, MAX_GUTTER_LINES);

  return (
    <div className="panel preview-panel">
      <PanelHeader
        panelKey={panelKey}
        kind="preview"
        icon={renderTypeIcon(detectedType)}
        title={basename}
        subtitle={dirname || "."}
        chips={
          <>
            {isDirty && <span className="chip warn">unsaved</span>}
            {saveStatus === "saved" && <span className="chip ok">saved</span>}
            {saveStatus === "error" && <span className="chip err">save failed</span>}
            {stat && <span className="chip">{formatBytes(stat.size_bytes)}</span>}
            {dimensions && (
              <span className="chip">
                {dimensions.width}×{dimensions.height}
              </span>
            )}
          </>
        }
        actions={actions}
      />

      <div className={`pv ${viewMode === "edit" ? "pv-edit-mode" : ""}`}>
        {loading && <div className="pv-loading">Reading file…</div>}
        {error && <div className="pv-err">{error}</div>}
        {!loading && !error && (
          <>
            {viewMode === "edit" ? (
              <div className="binbox-editor">
                <div ref={gutterRef} className="binbox-editor-gutter" aria-hidden="true">
                  {Array.from({ length: gutterLines }).map((_, i) => (
                    <div key={i + 1} className="binbox-editor-line-no">
                      {i + 1}
                    </div>
                  ))}
                  {lineCount > MAX_GUTTER_LINES && (
                    <div className="binbox-editor-line-no">…</div>
                  )}
                </div>
                <textarea
                  ref={textareaRef}
                  className="binbox-editor-textarea"
                  aria-label="Code editor"
                  value={editContent}
                  onChange={handleTextareaChange}
                  onKeyDown={handleKeyDown}
                  onScroll={(e) => {
                    if (gutterRef.current) {
                      gutterRef.current.scrollTop = e.currentTarget.scrollTop;
                    }
                  }}
                  spellCheck={false}
                  autoCapitalize="off"
                  autoComplete="off"
                />
              </div>
            ) : (
              <>
                {detectedType === "image" && (
                  <ImagePreview path={path} rev={imageRev} onDimensions={setDimensions} />
                )}
                {detectedType === "markdown" && (
                  viewMode === "rendered" ? (
                    <MarkdownPreview content={content} />
                  ) : (
                    <pre className="pv-raw"><code>{content}</code></pre>
                  )
                )}
                {detectedType === "diff" && (
                  viewMode === "rendered" ? (
                    <DiffPreview content={content} />
                  ) : (
                    <pre className="pv-raw"><code>{content}</code></pre>
                  )
                )}
                {detectedType === "text" && (
                  <pre className="pv-raw"><code>{content}</code></pre>
                )}
              </>
            )}
          </>
        )}
      </div>
    </div>
  );
}

function getExtension(p: string): string {
  const name = p.split(/[/\\]/).pop() ?? "";
  const idx = name.lastIndexOf(".");
  return idx > 0 ? name.slice(idx + 1).toLowerCase() : "";
}

function detectType(ext: string, mode: Props["mode"]): "image" | "markdown" | "diff" | "text" {
  if (mode && mode !== "auto") return mode;
  if (["png", "jpg", "jpeg", "svg", "webp", "gif", "ico", "bmp", "avif"].includes(ext)) {
    return "image";
  }
  if (["md", "markdown"].includes(ext)) {
    return "markdown";
  }
  if (["diff", "patch"].includes(ext)) {
    return "diff";
  }
  return "text";
}

function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

function renderTypeIcon(type: "image" | "markdown" | "diff" | "text") {
  if (type === "image") return <Image size={13} />;
  if (type === "diff") return <FileDiff size={13} />;
  return <FileText size={13} />;
}
