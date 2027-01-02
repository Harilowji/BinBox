import { memo, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Bot, Check, Copy, Eye, EyeOff, FilePlus, Play, RefreshCw, Send, Settings, Sparkles, Square, Trash2, X } from "lucide-react";
import { Channel, invoke } from "@tauri-apps/api/core";
import { PanelHeader, type HeadAction } from "../panel/PanelHeader";
import { useSessions } from "../store/sessions";
import { writeClipboardText } from "../terminal/clipboard";
import { sendTerminalCommand, snippetWriteArgs } from "./aiActions";
import {
  AiResponse,
  normalizeAiEndpoint,
  parseAiMessage,
  type AiInlineToken,
  type AiTextBlock,
} from "./aiMarkdown";

const MAX_AI_MESSAGES = 100;

const LANG_EXT_MAP: Record<string, string> = {
  bash: "sh",
  sh: "sh",
  zsh: "sh",
  powershell: "ps1",
  ps1: "ps1",
  pwsh: "ps1",
  bat: "bat",
  cmd: "cmd",
  ts: "ts",
  typescript: "ts",
  tsx: "tsx",
  js: "js",
  javascript: "js",
  jsx: "jsx",
  json: "json",
  rs: "rs",
  rust: "rs",
  py: "py",
  python: "py",
  css: "css",
  html: "html",
  md: "md",
  markdown: "md",
  yml: "yml",
  yaml: "yaml",
  toml: "toml",
  sql: "sql",
};

function suggestFileName(code: string, lang: string): string {
  if (code.includes("BINBOX_") || (/^[A-Z0-9_]+=/m.test(code) && lang.toLowerCase() === "text")) {
    return ".env";
  }
  const ext = LANG_EXT_MAP[lang.toLowerCase()];
  if (!ext) return "snippet.txt";
  return ext === "sh" || ext === "ps1" || ext === "bat" || ext === "cmd"
    ? `script.${ext}`
    : `snippet.${ext}`;
}

type Message = {
  id: string;
  role: "user" | "assistant";
  content: string;
  timestamp: number;
  /** Synthetic UI messages (welcome, cancel, error) are never sent back as LLM context. */
  synthetic?: boolean;
};

type ReasoningEffort = "none" | "low" | "medium" | "high" | "auto";

type AiConfig = {
  endpoint: string;
  apiKey: string;
  model: string;
  temperature: number;
  reasoningEffort: ReasoningEffort;
};

type LocalStreamEvent =
  | { event: "status"; status: number; content_type: string }
  | { event: "chunk"; data: string }
  | { event: "done" }
  | { event: "cancelled" }
  | { event: "error"; message: string; timed_out: boolean };

const DEFAULT_CONFIG: AiConfig = {
  endpoint: "http://127.0.0.1:1234/v1",
  apiKey: "",
  model: "qwen/qwen3.5-9b",
  temperature: 0.2,
  reasoningEffort: "none",
};

const WELCOME_MESSAGE = (): Message => ({
  id: "welcome",
  role: "assistant",
  synthetic: true,
  content:
    `Xin chào! Tôi là **BinBox AI Assistant** — Trợ lý không gian làm việc của bạn.\n\nTôi có thể giúp bạn:\n- 💻 **Sinh câu lệnh** và chạy thẳng vào Terminal BinBox với 1 click.\n- 📝 **Tạo mã nguồn** và lưu/mở trực tiếp vào Code Editor của BinBox.\n- 🔍 **Giải đáp** kiến trúc mã nguồn và sửa lỗi.\n\nMặc định sẵn sàng kết nối **LM Studio** (\`${DEFAULT_CONFIG.endpoint}\` · \`${DEFAULT_CONFIG.model}\`).`,
  timestamp: Date.now(),
});

const QUICK_ACTIONS = [
  { label: "🚀 Kiểm tra Git status", prompt: "Hãy cho tôi lệnh kiểm tra git status và giải thích ngắn gọn" },
  { label: "⚡ Chạy Dev Server", prompt: "Cho tôi lệnh khởi động dev server của dự án này" },
  { label: "📝 Tạo file cấu hình", prompt: "Tạo cho tôi một file cấu hình .env mẫu cho dự án Node/Rust" },
  { label: "🔍 Tối ưu hóa code", prompt: "Hướng dẫn ngắn gọn 3 bước tối ưu hóa hiệu năng cho ứng dụng React/Tauri" },
];

const renderInlineTokens = (tokens: AiInlineToken[], keyPrefix: string) =>
  tokens.map((tok, idx) => {
    const k = `${keyPrefix}_${idx}`;
    if (tok.type === "strong") return <strong key={k}>{tok.value}</strong>;
    if (tok.type === "em") return <em key={k}>{tok.value}</em>;
    if (tok.type === "code") return <code key={k} className="ai-inline-code">{tok.value}</code>;
    return <span key={k}>{tok.value}</span>;
  });

const renderTextBlocks = (blocks: AiTextBlock[], keyPrefix: string) =>
  blocks.map((block, bIdx) => {
    const bKey = `${keyPrefix}_blk${bIdx}`;
    if (block.type === "ul") {
      return (
        <ul key={bKey} className="ai-list">
          {block.items.map((item, iIdx) => (
            <li key={`${bKey}_li${iIdx}`}>{renderInlineTokens(item, `${bKey}_li${iIdx}`)}</li>
          ))}
        </ul>
      );
    }
    if (block.type === "ol") {
      return (
        <ol key={bKey} className="ai-list ordered">
          {block.items.map((item, iIdx) => (
            <li key={`${bKey}_li${iIdx}`}>{renderInlineTokens(item, `${bKey}_li${iIdx}`)}</li>
          ))}
        </ol>
      );
    }
    return (
      <p key={bKey} className="ai-paragraph">
        {renderInlineTokens(block.tokens, bKey)}
      </p>
    );
  });

type MessageRowProps = {
  message: Message;
  copiedId: string | null;
  ranCmdId: string | null;
  savedFileId: string | null;
  savingBlockId: string | null;
  savePending: boolean;
  saveFileName: string;
  saveError: string | null;
  saveOverwriteTarget: string | null;
  saveInputRef: React.RefObject<HTMLInputElement | null>;
  onCopy: (code: string, blockId: string) => void;
  onRun: (code: string, blockId: string) => void;
  onOpenSave: (code: string, blockId: string, lang: string) => void;
  onChangeSaveName: (val: string) => void;
  onConfirmSave: (forceOverwrite?: boolean) => void;
  onCancelSave: () => void;
};

const AiMessageRow = memo(function AiMessageRow({
  message,
  copiedId,
  ranCmdId,
  savedFileId,
  savingBlockId,
  savePending,
  saveFileName,
  saveError,
  saveOverwriteTarget,
  saveInputRef,
  onCopy,
  onRun,
  onOpenSave,
  onChangeSaveName,
  onConfirmSave,
  onCancelSave,
}: MessageRowProps) {
  const parts = useMemo(() => parseAiMessage(message.content), [message.content]);

  return (
    <div className={`ai-message ${message.role}`}>
      <div className="ai-avatar">
        {message.role === "assistant" ? <Bot size={15} /> : "You"}
      </div>
      <div className="ai-bubble">
        {parts.map((part, index) => {
          if (part.type === "code") {
            const { lang, code } = part;
            const blockId = `${message.id}_b${index}`;
            const isSavingThis = savingBlockId === blockId;

            return (
              <div key={index} className="ai-code-block">
                <div className="ai-code-header">
                  <span className="ai-code-lang">{lang || "code"}</span>
                  <div className="ai-code-actions">
                    <button
                      type="button"
                      className="ai-action-btn"
                      title="Copy code"
                      onClick={() => onCopy(code, blockId)}
                    >
                      {copiedId === blockId ? <Check size={12} /> : <Copy size={12} />}
                      <span>{copiedId === blockId ? "Copied" : "Copy"}</span>
                    </button>
                    <button
                      type="button"
                      className="ai-action-btn"
                      title="Chạy lệnh trong Terminal"
                      disabled={message.synthetic}
                      onClick={() => onRun(code, blockId)}
                    >
                      {ranCmdId === blockId ? <Check size={12} /> : <Play size={12} />}
                      <span>{ranCmdId === blockId ? "Sent" : "Run in Terminal"}</span>
                    </button>
                    <button
                      type="button"
                      className="ai-action-btn"
                      title="Lưu thành file và mở trong Workspace"
                      disabled={message.synthetic || savePending}
                      onClick={() => onOpenSave(code, blockId, lang)}
                    >
                      {savedFileId === blockId ? <Check size={12} /> : <FilePlus size={12} />}
                      <span>{savedFileId === blockId ? "Saved" : "Save to File"}</span>
                    </button>
                  </div>
                </div>
                {isSavingThis && (
                  <div className="ai-save-bar">
                    <div className="ai-save-row">
                      <input
                        ref={saveInputRef}
                        type="text"
                        className="ai-save-input"
                        value={saveFileName}
                        disabled={savePending}
                        placeholder="snippet.txt"
                        onChange={(e) => onChangeSaveName(e.target.value)}
                        onKeyDown={(e) => {
                          if (e.key === "Enter" && !e.nativeEvent.isComposing) {
                            e.preventDefault();
                            if (!e.repeat && !saveOverwriteTarget) onConfirmSave();
                          } else if (e.key === "Escape") {
                            e.preventDefault();
                            onCancelSave();
                          }
                        }}
                      />
                      <button
                        type="button"
                        className="ai-action-btn primary"
                        disabled={savePending}
                        onClick={() => onConfirmSave(Boolean(saveOverwriteTarget))}
                      >
                        {saveOverwriteTarget ? "Overwrite" : "Save"}
                      </button>
                      <button type="button" className="ai-action-btn" disabled={savePending} onClick={onCancelSave}>
                        Cancel
                      </button>
                    </div>
                    {saveOverwriteTarget && (
                      <div className="ai-save-err">
                        Tệp đã tồn tại: {saveOverwriteTarget}. Bấm Overwrite để ghi đè.
                      </div>
                    )}
                    {saveError && <div className="ai-save-err">{saveError}</div>}
                  </div>
                )}
                <pre className="ai-code-pre">
                  <code>{code}</code>
                </pre>
              </div>
            );
          }

          return (
            <div key={index} className="ai-text-part">
              {renderTextBlocks(part.blocks, `${message.id}_t${index}`)}
            </div>
          );
        })}
      </div>
    </div>
  );
});

export function AiPanel({ panelKey }: { panelKey: string }) {
  const [config, setConfig] = useState<AiConfig>(() => {
    try {
      const saved = localStorage.getItem("binbox:ai-config");
      if (saved) {
        const parsed = JSON.parse(saved);
        const eff = parsed.reasoningEffort;
        const reasoningEffort: ReasoningEffort =
          eff === "none" || eff === "low" || eff === "medium" || eff === "high" || eff === "auto"
            ? eff
            : DEFAULT_CONFIG.reasoningEffort;
        const temp =
          typeof parsed.temperature === "number" && Number.isFinite(parsed.temperature)
            ? Math.max(0, Math.min(2, parsed.temperature))
            : DEFAULT_CONFIG.temperature;
        return {
          endpoint: typeof parsed.endpoint === "string" && parsed.endpoint.trim()
            ? parsed.endpoint
            : DEFAULT_CONFIG.endpoint,
          model: typeof parsed.model === "string" && parsed.model.trim()
            ? parsed.model
            : DEFAULT_CONFIG.model,
          apiKey: "",
          temperature: temp,
          reasoningEffort,
        };
      }
    } catch {}
    return { ...DEFAULT_CONFIG };
  });

  const [showConfig, setShowConfig] = useState(false);
  const [showApiKey, setShowApiKey] = useState(false);
  const [messages, setMessages] = useState<Message[]>(() => [WELCOME_MESSAGE()]);

  const [input, setInput] = useState("");
  const [loading, setLoading] = useState(false);
  const [copiedId, setCopiedId] = useState<string | null>(null);
  const [ranCmdId, setRanCmdId] = useState<string | null>(null);
  const [savedFileId, setSavedFileId] = useState<string | null>(null);
  const [savingBlock, setSavingBlock] = useState<{ id: string; code: string } | null>(null);
  const [saveFileName, setSaveFileName] = useState("");
  const [saveError, setSaveError] = useState<string | null>(null);
  const [saveOverwriteTarget, setSaveOverwriteTarget] = useState<string | null>(null);
  const [savePending, setSavePending] = useState(false);
  const savePendingRef = useRef(false);

  const messagesEndRef = useRef<HTMLDivElement>(null);
  const textareaRef = useRef<HTMLTextAreaElement>(null);
  const saveInputRef = useRef<HTMLInputElement>(null);
  const mountedRef = useRef(true);
  const abortControllerRef = useRef<AbortController | null>(null);
  const activeRequestIdRef = useRef<string | null>(null);
  const streamFlushFrameRef = useRef<number | null>(null);
  const feedbackTimersRef = useRef<Set<number>>(new Set());

  const scheduleFeedback = useCallback((fn: () => void, ms: number) => {
    const id = window.setTimeout(() => {
      feedbackTimersRef.current.delete(id);
      if (mountedRef.current) fn();
    }, ms);
    feedbackTimersRef.current.add(id);
  }, []);

  const cancelActiveStream = useCallback(() => {
    activeRequestIdRef.current = null;
    abortControllerRef.current?.abort();
    abortControllerRef.current = null;
    if (streamFlushFrameRef.current !== null) {
      window.cancelAnimationFrame(streamFlushFrameRef.current);
      streamFlushFrameRef.current = null;
    }
  }, []);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      cancelActiveStream();
      for (const id of feedbackTimersRef.current) window.clearTimeout(id);
      feedbackTimersRef.current.clear();
    };
  }, [cancelActiveStream]);

  useEffect(() => {
    try {
      localStorage.setItem(
        "binbox:ai-config",
        JSON.stringify({
          endpoint: config.endpoint,
          model: config.model,
          temperature: config.temperature,
          reasoningEffort: config.reasoningEffort,
        }),
      );
    } catch {}
  }, [config.endpoint, config.model, config.temperature, config.reasoningEffort]);

  useEffect(() => {
    messagesEndRef.current?.scrollIntoView({ behavior: "auto" });
  }, [messages.length, loading]);

  const appendMessage = useCallback((msg: Message) => {
    setMessages((prev) => [...prev, msg].slice(-MAX_AI_MESSAGES));
  }, []);

  const handleSend = async (userPrompt?: string) => {
    const textToSend = (userPrompt ?? input).trim();
    if (!textToSend || loading || activeRequestIdRef.current) return;

    const normalized = normalizeAiEndpoint(config.endpoint);
    if (!normalized.ok) {
      appendMessage({
        id: `msg_${Date.now()}_err`,
        role: "assistant",
        synthetic: true,
        content: `⚠️ ${normalized.error}`,
        timestamp: Date.now(),
      });
      return;
    }

    if (!userPrompt) setInput("");
    const userMsg: Message = {
      id: `msg_${Date.now()}_u`,
      role: "user",
      content: textToSend,
      timestamp: Date.now(),
    };
    const historyContext = messages
      .filter((m) => !m.synthetic)
      .slice(-8)
      .map((m) => ({ role: m.role, content: m.content }));

    const reqId = `ai_${panelKey}_${Date.now()}_${Math.random().toString(36).slice(2, 7)}`;
    const assistantMsgId = `msg_${Date.now()}_a`;
    appendMessage(userMsg);
    setLoading(true);
    activeRequestIdRef.current = reqId;

    const payloadObj: Record<string, unknown> = {
      model: config.model.trim() || DEFAULT_CONFIG.model,
      messages: [
        {
          role: "system",
          content:
            "Bạn là BinBox AI Assistant, trợ lý tích hợp trong BinBox Studio trên Windows. Khi cung cấp câu lệnh terminal hoặc mã nguồn, hãy đặt trong khối code markdown (```powershell, ```bash, ```ts, ```rust...). Trả lời ngắn gọn, chính xác và thực tế.",
        },
        ...historyContext,
        { role: "user", content: textToSend },
      ],
      temperature: config.temperature,
      stream: true,
    };
    if (config.reasoningEffort !== "auto") {
      payloadObj.reasoning_effort = config.reasoningEffort;
    }
    const bodyJson = JSON.stringify(payloadObj);

    const response = new AiResponse();
    const controller = new AbortController();
    abortControllerRef.current = controller;
    let timedOut = false;
    let timer: number;
    const resetTimer = () => {
      window.clearTimeout(timer);
      timer = window.setTimeout(() => {
        timedOut = true;
        controller.abort();
      }, 90_000);
    };
    resetTimer();

    const showReply = (visible: string, synthetic: boolean) => {
      if (!mountedRef.current || activeRequestIdRef.current !== reqId) return;
      if (!visible) return;
      setMessages((prev) => {
        if (!prev.some((m) => m.id === assistantMsgId)) {
          return [
            ...prev,
            { id: assistantMsgId, role: "assistant" as const, content: visible, synthetic, timestamp: Date.now() },
          ].slice(-MAX_AI_MESSAGES);
        }
        return prev.map((m) => (m.id === assistantMsgId ? { ...m, content: visible, synthetic } : m));
      });
    };

    const consumeRawChunk = (chunk: string) => {
      resetTimer();
      response.push(chunk);
      if (streamFlushFrameRef.current === null) {
        streamFlushFrameRef.current = window.requestAnimationFrame(() => {
          streamFlushFrameRef.current = null;
          showReply(response.visible(), true);
        });
      }
    };

    try {
      const useRustLocalProxy =
        typeof window !== "undefined" &&
        "__TAURI_INTERNALS__" in window &&
        normalized.isLocal &&
        normalized.protocol === "http:";

      if (useRustLocalProxy) {
        await new Promise<void>((resolve, reject) => {
          const channel = new Channel<LocalStreamEvent>();
          let settled = false;
          let postInvokeTimer: number | null = null;
          const cleanup = () => {
            controller.signal.removeEventListener("abort", cancel);
            if (postInvokeTimer !== null) {
              window.clearTimeout(postInvokeTimer);
              postInvokeTimer = null;
            }
          };
          const safeResolve = () => {
            if (settled) return;
            settled = true;
            cleanup();
            resolve();
          };
          const safeReject = (err: unknown) => {
            if (settled) return;
            settled = true;
            cleanup();
            reject(err);
          };
          const cancel = () => {
            invoke("ai_local_chat_cancel", { requestId: reqId }).catch(() => {});
            safeReject(new Error("Aborted"));
          };
          controller.signal.addEventListener("abort", cancel, { once: true });
          channel.onmessage = (ev) => {
            if (settled || controller.signal.aborted || response.done || activeRequestIdRef.current !== reqId) return;
            if (ev.event === "chunk") {
              try {
                consumeRawChunk(ev.data);
                if (response.done) safeResolve();
              } catch (err) {
                safeReject(err);
              }
            } else if (ev.event === "status") {
              resetTimer();
            } else if (ev.event === "error") {
              timedOut = ev.timed_out;
              safeReject(new Error(ev.message));
            } else if (ev.event === "cancelled") {
              safeReject(new Error("Đã hủy yêu cầu hiện tại."));
            } else {
              safeResolve();
            }
          };

          invoke("ai_local_chat_stream", {
            requestId: reqId,
            endpoint: normalized.url,
            apiKey: config.apiKey.trim() || null,
            bodyJson,
            timeoutSecs: 90,
            onEvent: channel,
          })
            .then(() => {
              if (!settled) {
                postInvokeTimer = window.setTimeout(() => safeResolve(), 50);
              }
            })
            .catch(safeReject);
        });
      } else {
          const hasApiKey = Boolean(config.apiKey.trim());
          const res = await fetch(normalized.url, {
            method: "POST",
            signal: controller.signal,
            headers: {
              "Content-Type": "application/json",
              Accept: "text/event-stream, application/json",
              ...(hasApiKey ? { Authorization: `Bearer ${config.apiKey.trim()}` } : {}),
            },
            body: bodyJson,
          });
          resetTimer();
          if (!res.ok) {
            const errText = await res.text().catch(() => "");
            throw new Error(`HTTP ${res.status}${errText ? `: ${errText.slice(0, 200)}` : ""}`);
          }
          if (res.body) {
            const reader = res.body.getReader();
            const decoder = new TextDecoder("utf-8");
            while (!response.done) {
              const { value, done } = await reader.read();
              if (done) break;
              consumeRawChunk(decoder.decode(value, { stream: true }));
            }
            if (!response.done) consumeRawChunk(decoder.decode());
          } else {
            consumeRawChunk(await res.text());
          }
      }

      if (!mountedRef.current || activeRequestIdRef.current !== reqId) return;
      if (streamFlushFrameRef.current !== null) {
        window.cancelAnimationFrame(streamFlushFrameRef.current);
        streamFlushFrameRef.current = null;
      }
      const finalText = response.finish();
      showReply(finalText || "Không nhận được phản hồi từ mô hình AI.", !finalText);
    } catch (err: any) {
      if (!mountedRef.current || activeRequestIdRef.current !== reqId) return;
      const msg = timedOut
        ? "Quá thời gian chờ phản hồi từ AI Endpoint (90s)."
        : `⚠️ Không thể kết nối tới AI Endpoint (${normalized.url}): ${err?.message || String(err)}.\n\nKiểm tra lại LM Studio / Ollama đang chạy và tên model trong **AI Settings**.`;
      appendMessage({
        id: `msg_${Date.now()}_err`,
        role: "assistant",
        synthetic: true,
        content: msg,
        timestamp: Date.now(),
      });
    } finally {
      window.clearTimeout(timer!);
      // Also stop a keep-alive response after [DONE] or a malformed SSE event.
      controller.abort();
      if (mountedRef.current && activeRequestIdRef.current === reqId) {
        cancelActiveStream();
        setLoading(false);
      }
    }
  };

  const handleCancelRequest = () => {
    if (!activeRequestIdRef.current) return;
    cancelActiveStream();
    setLoading(false);
    appendMessage({
      id: `msg_${Date.now()}_cancel`,
      role: "assistant",
      synthetic: true,
      content: "Đã hủy yêu cầu hiện tại.",
      timestamp: Date.now(),
    });
  };

  const runCommandInTerminal = useCallback(
    (cmd: string, btnId: string) => {
      if (!sendTerminalCommand(useSessions.getState(), panelKey, cmd)) return;
      setRanCmdId(btnId);
      scheduleFeedback(() => setRanCmdId(null), 2000);
    },
    [panelKey, scheduleFeedback],
  );

  const openSaveSnippetPrompt = useCallback(
    (code: string, btnId: string, lang: string) => {
      setSavingBlock({ id: btnId, code });
      setSaveFileName(suggestFileName(code, lang));
      setSaveError(null);
      setSaveOverwriteTarget(null);
      scheduleFeedback(() => saveInputRef.current?.focus(), 20);
    },
    [scheduleFeedback],
  );

  const confirmSaveSnippet = useCallback(
    async (forceOverwrite = false) => {
      if (!savingBlock || savePendingRef.current) return;
      if (!saveFileName.trim()) {
        setSaveError("Vui lòng nhập tên tệp.");
        return;
      }
      savePendingRef.current = true;
      setSavePending(true);
      let targetPath = "";
      try {
        const sessions = useSessions.getState();
        const activePanels = sessions.panels;
        const lastTerm = sessions.lastFocusedTerminalKey
          ? activePanels.find((p) => p.key === sessions.lastFocusedTerminalKey)
          : undefined;
        const panelBaseCwd =
          lastTerm?.cwd ||
          activePanels.find((p) => (p.type === undefined || p.type === "terminal") && p.cwd)?.cwd ||
          activePanels.find((p) => p.type === "explorer" && p.path)?.path ||
          "";

        const baseDir = panelBaseCwd || (await invoke<string>("fs_cwd").catch(() => ""));
        if (!/^[a-zA-Z]:[\\/]/.test(saveFileName.trim()) && !baseDir) {
          setSaveError("Không xác định được thư mục làm việc hiện tại. Vui lòng nhập đường dẫn đầy đủ.");
          return;
        }
        const args = snippetWriteArgs(
          saveFileName,
          baseDir,
          savingBlock.code,
          forceOverwrite ? saveOverwriteTarget : null,
        );
        targetPath = args.path;

        await invoke("fs_write_text", args);
        if (!mountedRef.current) return;
        useSessions.getState().openPreview(args.path, "row");
        const savedId = savingBlock.id;
        setSavingBlock(null);
        setSaveError(null);
        setSaveOverwriteTarget(null);
        setSavedFileId(savedId);
        scheduleFeedback(() => setSavedFileId(null), 2500);
      } catch (e: unknown) {
        if (!mountedRef.current) return;
        const msg = e instanceof Error ? e.message : String(e);
        if (msg === "FILE_EXISTS" && targetPath) {
          setSaveOverwriteTarget(targetPath);
          setSaveError(null);
          return;
        }
        setSaveError(msg.startsWith("Tên ") || msg.startsWith("Thư mục ") ? msg : `Lỗi khi lưu file: ${msg}`);
      } finally {
        savePendingRef.current = false;
        if (mountedRef.current) setSavePending(false);
      }
    },
    [savingBlock, saveFileName, saveOverwriteTarget, scheduleFeedback],
  );

  const copyToClipboard = useCallback(
    (text: string, id: string) => {
      writeClipboardText(text)
        .then(() => {
          if (!mountedRef.current) return;
          setCopiedId(id);
          scheduleFeedback(() => setCopiedId(null), 2000);
        })
        .catch(() => {});
    },
    [scheduleFeedback],
  );

  const handleChangeSaveName = useCallback((val: string) => {
    setSaveFileName(val);
    setSaveOverwriteTarget(null);
    setSaveError(null);
  }, []);

  const handleCancelSave = useCallback(() => {
    setSavingBlock(null);
    setSaveOverwriteTarget(null);
    setSaveError(null);
  }, []);

  const endpointMeta = useMemo(() => normalizeAiEndpoint(config.endpoint), [config.endpoint]);
  const endpointHost = useMemo(() => {
    if (!endpointMeta.ok) return "Endpoint chưa hợp lệ";
    try {
      return new URL(endpointMeta.url).host;
    } catch {
      return "Endpoint chưa hợp lệ";
    }
  }, [endpointMeta]);
  const chipLabel = useMemo(() => {
    const model = config.model.trim() || "No model";
    if (!endpointMeta.ok) return "Invalid endpoint";
    if (endpointMeta.isLocal && !config.apiKey.trim()) return `${model} · local`;
    return model;
  }, [config.model, config.apiKey, endpointMeta]);

  const headerActions: HeadAction[] = [
    {
      id: "config",
      label: "AI Settings",
      inline: true,
      active: showConfig,
      icon: <Settings size={13} />,
      onClick: () => setShowConfig((s) => !s),
    },
    {
      id: "clear",
      label: "Clear chat",
      icon: <Trash2 size={13} />,
      onClick: () => {
        cancelActiveStream();
        handleCancelSave();
        setLoading(false);
        setMessages([
          {
            id: "welcome",
            role: "assistant",
            synthetic: true,
            content: "Đã làm mới cuộc trò chuyện. Tôi có thể giúp gì cho bạn?",
            timestamp: Date.now(),
          },
        ]);
      },
    },
  ];

  return (
    <div className="panel ai-panel">
      <PanelHeader
        panelKey={panelKey}
        kind="preview"
        icon={<Sparkles size={14} />}
        title="BinBox AI Agent"
        subtitle={endpointHost}
        chips={
          <span className={endpointMeta.ok ? "chip ok" : "chip err"} title={config.endpoint}>
            {chipLabel}
          </span>
        }
        actions={headerActions}
      />

      {showConfig && (
        <div className="ai-config-drawer">
          <div className="ai-config-header">
            <h4>Cấu hình AI Model & Provider</h4>
            <button
              type="button"
              className="ai-close-btn"
              onClick={() => setShowConfig(false)}
              aria-label="Close AI settings"
            >
              <X size={14} />
            </button>
          </div>
          <div className="ai-config-field">
            <label htmlFor={`ai-ep-${panelKey}`}>API Endpoint (LM Studio / Ollama / OpenAI):</label>
            <input
              id={`ai-ep-${panelKey}`}
              type="text"
              value={config.endpoint}
              placeholder={DEFAULT_CONFIG.endpoint}
              onChange={(e) => setConfig((c) => ({ ...c, endpoint: e.target.value }))}
            />
          </div>
          <div className="ai-config-field">
            <label htmlFor={`ai-model-${panelKey}`}>Tên Model:</label>
            <input
              id={`ai-model-${panelKey}`}
              type="text"
              value={config.model}
              placeholder={DEFAULT_CONFIG.model}
              onChange={(e) => setConfig((c) => ({ ...c, model: e.target.value }))}
            />
          </div>
          <div className="ai-config-row-2">
            <div className="ai-config-field">
              <label htmlFor={`ai-temp-${panelKey}`}>Temperature ({config.temperature.toFixed(1)}):</label>
              <input
                id={`ai-temp-${panelKey}`}
                type="number"
                min={0}
                max={2}
                step={0.1}
                value={config.temperature}
                onChange={(e) => {
                  const v = Number.parseFloat(e.target.value);
                  setConfig((c) => ({
                    ...c,
                    temperature: Number.isFinite(v) ? Math.max(0, Math.min(2, v)) : 0.2,
                  }));
                }}
              />
            </div>
            <div className="ai-config-field">
              <label htmlFor={`ai-effort-${panelKey}`}>Reasoning Effort:</label>
              <select
                id={`ai-effort-${panelKey}`}
                className="ai-config-select"
                value={config.reasoningEffort}
                onChange={(e) =>
                  setConfig((c) => ({ ...c, reasoningEffort: e.target.value as ReasoningEffort }))
                }
              >
                <option value="none">none (nhanh, tắt &lt;think&gt;)</option>
                <option value="low">low</option>
                <option value="medium">medium</option>
                <option value="high">high</option>
                <option value="auto">auto (không gửi trường)</option>
              </select>
            </div>
          </div>
          <div className="ai-config-field">
            <label htmlFor={`ai-key-${panelKey}`}>API Key (để trống nếu dùng LM Studio / Ollama local):</label>
            <div className="ai-key-input-row">
              <input
                id={`ai-key-${panelKey}`}
                type={showApiKey ? "text" : "password"}
                value={config.apiKey}
                placeholder="sk-..."
                onChange={(e) => setConfig((c) => ({ ...c, apiKey: e.target.value }))}
              />
              <button
                type="button"
                className="ai-key-toggle"
                onClick={() => setShowApiKey((v) => !v)}
                aria-label={showApiKey ? "Hide API key" : "Show API key"}
                aria-pressed={showApiKey}
                title={showApiKey ? "Hide API key" : "Show API key"}
              >
                {showApiKey ? <EyeOff size={14} /> : <Eye size={14} />}
              </button>
            </div>
            <span className="ai-config-hint">Key chỉ giữ trong RAM của phiên làm việc hiện tại, không ghi ra ổ đĩa.</span>
          </div>
        </div>
      )}

      <div className="ai-chat-body">
        <div className="ai-messages-list">
          {messages.map((m) => (
            <AiMessageRow
              key={m.id}
              message={m}
              copiedId={copiedId}
              ranCmdId={ranCmdId}
              savedFileId={savedFileId}
              savingBlockId={savingBlock?.id ?? null}
              savePending={savePending}
              saveFileName={saveFileName}
              saveError={saveError}
              saveOverwriteTarget={saveOverwriteTarget}
              saveInputRef={saveInputRef}
              onCopy={copyToClipboard}
              onRun={runCommandInTerminal}
              onOpenSave={openSaveSnippetPrompt}
              onChangeSaveName={handleChangeSaveName}
              onConfirmSave={confirmSaveSnippet}
              onCancelSave={handleCancelSave}
            />
          ))}
          {loading && (
            <div className="ai-message assistant">
              <div className="ai-avatar">
                <Bot size={15} />
              </div>
              <div className="ai-bubble ai-typing">
                <RefreshCw size={13} className="spin" /> Đang phản hồi từ {config.model || "AI"}...
              </div>
            </div>
          )}
          <div ref={messagesEndRef} />
        </div>

        {messages.length <= 2 && (
          <div className="ai-quick-actions">
            {QUICK_ACTIONS.map((qa, i) => (
              <button
                key={i}
                type="button"
                className="ai-quick-chip"
                onClick={() => void handleSend(qa.prompt)}
              >
                {qa.label}
              </button>
            ))}
          </div>
        )}

        <div className="ai-input-bar">
          <textarea
            ref={textareaRef}
            className="ai-textarea"
            placeholder="Nhập yêu cầu cho AI (ví dụ: 'Viết lệnh kiểm tra git status')..."
            rows={1}
            value={input}
            onChange={(e) => setInput(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
                e.preventDefault();
                void handleSend();
              }
            }}
          />
          {loading ? (
            <button
              type="button"
              className="ai-send-btn cancel"
              onClick={handleCancelRequest}
              title="Stop request"
              aria-label="Stop request"
            >
              <Square size={13} />
            </button>
          ) : (
            <button
              type="button"
              className="ai-send-btn"
              disabled={!input.trim()}
              onClick={() => void handleSend()}
              title="Gửi (Enter)"
              aria-label="Send prompt"
            >
              <Send size={14} />
            </button>
          )}
        </div>
      </div>
    </div>
  );
}
