import { useEffect, useRef, useState } from "react";
import { Bot, Check, Copy, Eye, EyeOff, FilePlus, Play, RefreshCw, Send, Settings, Sparkles, Square, Trash2, X } from "lucide-react";
import { invoke } from "@tauri-apps/api/core";
import { PanelHeader, type HeadAction } from "../panel/PanelHeader";
import { useSessions } from "../store/sessions";
import { writeClipboardText } from "../terminal/clipboard";
import { parseAiMessage, type AiInlineToken, type AiTextBlock } from "./aiMarkdown";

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
};

type AiConfig = {
  endpoint: string;
  apiKey: string;
  model: string;
};

const DEFAULT_CONFIG: AiConfig = {
  endpoint: "http://localhost:11434/v1",
  apiKey: "",
  model: "llama3",
};

const QUICK_ACTIONS = [
  { label: "🚀 Kiểm tra Git status", prompt: "Hãy cho tôi lệnh kiểm tra git status và giải thích ngắn gọn" },
  { label: "⚡ Chạy Dev Server", prompt: "Cho tôi lệnh khởi động dev server của dự án này" },
  { label: "📝 Tạo file cấu hình", prompt: "Tạo cho tôi một file cấu hình .env mẫu cho dự án Node/Rust" },
  { label: "🔍 Tối ưu hóa code", prompt: "Hướng dẫn các bước tối ưu hóa hiệu năng cho ứng dụng React/Tauri" },
];

export function AiPanel({ panelKey }: { panelKey: string }) {
  const [config, setConfig] = useState<AiConfig>(() => {
    let apiKey = "";
    try {
      apiKey = sessionStorage.getItem("binbox:ai-api-key") || "";
    } catch {}
    try {
      const saved = localStorage.getItem("binbox:ai-config");
      if (saved) {
        const parsed = JSON.parse(saved);
        if (!apiKey && typeof parsed.apiKey === "string" && parsed.apiKey) {
          apiKey = parsed.apiKey;
          try {
            sessionStorage.setItem("binbox:ai-api-key", apiKey);
          } catch {}
        }
        return {
          endpoint: typeof parsed.endpoint === "string" ? parsed.endpoint : DEFAULT_CONFIG.endpoint,
          model: typeof parsed.model === "string" ? parsed.model : DEFAULT_CONFIG.model,
          apiKey,
        };
      }
    } catch {}
    return { ...DEFAULT_CONFIG, apiKey };
  });

  const [showConfig, setShowConfig] = useState(false);
  const [showApiKey, setShowApiKey] = useState(false);
  const [messages, setMessages] = useState<Message[]>([
    {
      id: "welcome",
      role: "assistant",
      content:
        "Xin chào! Tôi là **BinBox AI Assistant** — Trợ lý không gian làm việc của bạn.\n\nTôi có thể giúp bạn:\n- 💻 **Sinh câu lệnh** và chạy thẳng vào Terminal BinBox với 1 click.\n- 📝 **Tạo mã nguồn** và lưu/mở trực tiếp vào Code Editor của BinBox.\n- 🔍 **Giải đáp** kiến trúc mã nguồn và sửa lỗi.\n\nBạn muốn làm gì hôm nay?",
      timestamp: Date.now(),
    },
  ]);

  const [input, setInput] = useState("");
  const [loading, setLoading] = useState(false);
  const [copiedId, setCopiedId] = useState<string | null>(null);
  const [ranCmdId, setRanCmdId] = useState<string | null>(null);
  const [savedFileId, setSavedFileId] = useState<string | null>(null);
  const [savingBlock, setSavingBlock] = useState<{ id: string; code: string } | null>(null);
  const [saveFileName, setSaveFileName] = useState("");
  const [saveError, setSaveError] = useState<string | null>(null);

  const messagesEndRef = useRef<HTMLDivElement>(null);
  const textareaRef = useRef<HTMLTextAreaElement>(null);
  const saveInputRef = useRef<HTMLInputElement>(null);
  const mountedRef = useRef(true);
  const abortControllerRef = useRef<AbortController | null>(null);
  const requestCancelledRef = useRef(false);
  const feedbackTimersRef = useRef<Set<number>>(new Set());

  const scheduleFeedback = (fn: () => void, ms: number) => {
    const id = window.setTimeout(() => {
      feedbackTimersRef.current.delete(id);
      if (mountedRef.current) fn();
    }, ms);
    feedbackTimersRef.current.add(id);
  };

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      abortControllerRef.current?.abort();
      abortControllerRef.current = null;
      for (const id of feedbackTimersRef.current) window.clearTimeout(id);
      feedbackTimersRef.current.clear();
    };
  }, []);

  useEffect(() => {
    try {
      localStorage.setItem(
        "binbox:ai-config",
        JSON.stringify({ endpoint: config.endpoint, model: config.model }),
      );
    } catch {}
    try {
      if (config.apiKey) {
        sessionStorage.setItem("binbox:ai-api-key", config.apiKey);
      } else {
        sessionStorage.removeItem("binbox:ai-api-key");
      }
    } catch {}
  }, [config]);

  useEffect(() => {
    messagesEndRef.current?.scrollIntoView({ behavior: "smooth" });
  }, [messages, loading]);

  const handleSend = async (userPrompt?: string) => {
    const textToSend = userPrompt || input.trim();
    if (!textToSend || loading) return;

    if (!userPrompt) setInput("");

    const userMsg: Message = {
      id: `msg_${Date.now()}_u`,
      role: "user",
      content: textToSend,
      timestamp: Date.now(),
    };

    setMessages((prev) => [...prev, userMsg]);
    setLoading(true);
    requestCancelledRef.current = false;

    try {
      const trimmedEndpoint = config.endpoint.trim().replace(/\/+$/, "");
      const hasApiKey = Boolean(config.apiKey.trim());
      let parsedEndpoint: URL | null = null;
      if (trimmedEndpoint) {
        try {
          const candidate = new URL(trimmedEndpoint);
          if (candidate.protocol === "http:" || candidate.protocol === "https:") {
            parsedEndpoint = candidate;
          } else if (hasApiKey) {
            throw new Error("AI Endpoint chỉ hỗ trợ giao thức http:// hoặc https://.");
          }
        } catch (urlErr) {
          if (hasApiKey) {
            throw urlErr instanceof Error
              ? urlErr
              : new Error("Địa chỉ AI Endpoint không hợp lệ.");
          }
        }
      }
      const isLocalEndpoint =
        parsedEndpoint !== null &&
        /^(localhost|127\.0\.0\.1|\[::1\]|::1)$/i.test(parsedEndpoint.hostname);
      const allowLocalProbe =
        isLocalEndpoint &&
        (hasApiKey ||
          (typeof window !== "undefined" && "__TAURI_INTERNALS__" in window) ||
          trimmedEndpoint !== DEFAULT_CONFIG.endpoint);

      // Thử gọi OpenAI-compatible endpoint (Ollama local hoặc API cloud)
      if (parsedEndpoint && (hasApiKey || allowLocalProbe)) {
        abortControllerRef.current?.abort();
        const controller = new AbortController();
        abortControllerRef.current = controller;
        const timeoutMs = !hasApiKey && isLocalEndpoint ? 3500 : 30000;
        const timer = window.setTimeout(() => controller.abort(), timeoutMs);

        try {
          const res = await fetch(`${trimmedEndpoint}/chat/completions`, {
            method: "POST",
            signal: controller.signal,
            headers: {
              "Content-Type": "application/json",
              ...(hasApiKey ? { Authorization: `Bearer ${config.apiKey.trim()}` } : {}),
            },
            body: JSON.stringify({
              model: config.model || "gpt-3.5-turbo",
              messages: [
                {
                  role: "system",
                  content:
                    "Bạn là BinBox AI Assistant, trợ lý thông minh tích hợp sẵn trong BinBox Tiling Workspace trên Windows. Khi cung cấp câu lệnh terminal hoặc mã nguồn, hãy bao bọc trong code block (```bash hoặc ```rust/ts...). Trả lời ngắn gọn, chuẩn xác và thân thiện bằng tiếng Việt.",
                },
                ...messages.slice(-6).map((m) => ({ role: m.role, content: m.content })),
                { role: "user", content: textToSend },
              ],
              temperature: 0.7,
            }),
          });

          if (!mountedRef.current) return;
          if (res.ok) {
            const data = await res.json();
            if (!mountedRef.current) return;
            const assistantReply =
              data.choices?.[0]?.message?.content || "Không nhận được phản hồi từ mô hình AI.";
            setMessages((prev) => [
              ...prev,
              {
                id: `msg_${Date.now()}_a`,
                role: "assistant",
                content: assistantReply,
                timestamp: Date.now(),
              },
            ]);
            return;
          }

          const errText = await res.text().catch(() => "");
          if (hasApiKey || !isLocalEndpoint) {
            throw new Error(`HTTP ${res.status}${errText ? `: ${errText.slice(0, 180)}` : ""}`);
          }
        } catch (fetchErr) {
          if (!mountedRef.current) return;
          if (hasApiKey || !isLocalEndpoint) {
            throw fetchErr;
          }
          // Ollama local chưa chạy và không có API key -> chuyển sang Offline Assistant
        } finally {
          window.clearTimeout(timer);
          if (abortControllerRef.current === controller) {
            abortControllerRef.current = null;
          }
        }
      }

      // Chế độ Smart Assistant mẫu (offline mode / khi chưa cấu hình API key hoặc chưa bật Ollama)
      await new Promise<void>((resolve) => {
        const id = window.setTimeout(() => {
          feedbackTimersRef.current.delete(id);
          resolve();
        }, 350);
        feedbackTimersRef.current.add(id);
      });
      if (!mountedRef.current || requestCancelledRef.current) return;
      let demoResponse = "";

      const lower = textToSend.toLowerCase();
      if (lower.includes("git") || lower.includes("status")) {
        demoResponse =
          "Dưới đây là câu lệnh kiểm tra trạng thái Git hiện tại:\n\n```bash\ngit status -sb\n```\n\nBạn có thể bấm nút **Run in Terminal** bên dưới khối lệnh để thực thi ngay!";
      } else if (lower.includes("dev") || lower.includes("chạy") || lower.includes("server")) {
        demoResponse =
          "Để khởi động ứng dụng trong môi trường phát triển (Dev Server), hãy chạy lệnh:\n\n```bash\nnpm run dev\n```\n\nLệnh này sẽ khởi động Vite dev server trên cổng 1420.";
      } else if (lower.includes("env") || lower.includes("tạo file") || lower.includes("cấu hình")) {
        demoResponse =
          "Dưới đây là nội dung file cấu hình mẫu `.env`:\n\n```text\n# BinBox Environment Configuration\nPORT=3000\nNODE_ENV=development\nBINBOX_WORKSPACE_MODE=spiral\nAPI_SECRET_KEY=your_secret_key_here\n```\n\nBạn có thể bấm nút **Save to File** bên dưới để ghi thẳng file này vào dự án!";
      } else if (lower.includes("tối ưu") || lower.includes("hiệu năng") || lower.includes("react") || lower.includes("tauri")) {
        demoResponse =
          "Các bước tối ưu hóa hiệu năng thực tế cho **React + Tauri**:\n\n1. **Giảm re-render**: Tách state thay đổi liên tục (resize, scroll, audio level) khỏi component gốc.\n2. **Quản lý GPU/WebGL**: Giải phóng `WebglAddon` trên workspace ẩn và tạm dừng video nền khi cửa sổ mất focus.\n3. **Tối ưu IPC**: Batch chunk terminal và kiểm tra định kỳ qua `npm run check`.\n\n```bash\nnpm run check\n```";
      } else {
        demoResponse =
          `Tôi đã nhận yêu cầu của bạn: "${textToSend}" (chế độ **Local / Offline Mode**).\n\n💡 **Gợi ý:** Để kích hoạt mô hình AI thật sự (LLM), bấm vào nút **AI Settings** (biểu tượng bánh răng ở góc trên) để nhập API Key hoặc kết nối với Ollama local (\`http://localhost:11434/v1\`).\n\nDưới đây là câu lệnh hữu ích bạn có thể thử ngay:\n\n\`\`\`powershell\nGet-ChildItem -Directory\n\`\`\``;
      }

      setMessages((prev) => [
        ...prev,
        {
          id: `msg_${Date.now()}_a`,
          role: "assistant",
          content: demoResponse,
          timestamp: Date.now(),
        },
      ]);
    } catch (err: any) {
      if (!mountedRef.current) return;
      if (requestCancelledRef.current || err?.name === "AbortError") {
        setMessages((prev) => [
          ...prev,
          {
            id: `msg_${Date.now()}_a`,
            role: "assistant",
            content: "⏹️ Đã hủy yêu cầu hiện tại.",
            timestamp: Date.now(),
          },
        ]);
        return;
      }
      setMessages((prev) => [
        ...prev,
        {
          id: `msg_${Date.now()}_a`,
          role: "assistant",
          content: `⚠️ Không thể kết nối tới AI Endpoint: ${err.message || err}.\n\nBạn có thể mở cài đặt AI để kiểm tra địa chỉ API Endpoint, API Key và tên Model.`,
          timestamp: Date.now(),
        },
      ]);
    } finally {
      if (mountedRef.current) setLoading(false);
    }
  };

  const handleCancelRequest = () => {
    requestCancelledRef.current = true;
    abortControllerRef.current?.abort();
    abortControllerRef.current = null;
    setLoading(false);
  };

  const runCommandInTerminal = (cmd: string, btnId: string) => {
    const cleanCmd = cmd.trim();
    if (!cleanCmd) return;

    const sessions = useSessions.getState();
    const activeWs = sessions.workspaces.find((w) => w.id === sessions.activeWorkspaceId);
    const activePanels = activeWs?.panels ?? sessions.panels;
    const focusedKey = activeWs?.focused ?? sessions.focused;
    const focusedPanel = activePanels.find((p) => p.key === focusedKey);
    const targetTerm =
      focusedPanel && (focusedPanel.type ?? "terminal") === "terminal"
        ? focusedPanel
        : activePanels.find((p) => (p.type ?? "terminal") === "terminal");

    const targetKey = targetTerm?.key ?? sessions.split("row", { type: "terminal" }, panelKey);
    if (targetKey) {
      window.dispatchEvent(
        new CustomEvent("binbox:run-command", {
          detail: { cmd: cleanCmd, panelKey: targetKey },
        }),
      );
    }

    setRanCmdId(btnId);
    scheduleFeedback(() => setRanCmdId(null), 2000);
  };

  const openSaveSnippetPrompt = (code: string, btnId: string, lang: string) => {
    setSavingBlock({ id: btnId, code });
    setSaveFileName(suggestFileName(code, lang));
    setSaveError(null);
    scheduleFeedback(() => saveInputRef.current?.focus(), 20);
  };

  const confirmSaveSnippet = async () => {
    if (!savingBlock) return;
    const trimmedName = saveFileName.trim();
    if (!trimmedName) {
      setSaveError("Vui lòng nhập tên tệp.");
      return;
    }
    if (
      trimmedName.includes("..") ||
      /^(\\\\|\/\/)/.test(trimmedName) ||
      /[\x00-\x1f]/.test(trimmedName)
    ) {
      setSaveError("Tên tệp không hợp lệ.");
      return;
    }

    try {
      const cwd = await invoke<string>("fs_cwd").catch(() => ".");
      const normalizedCwd = cwd.replace(/[/\\]+$/, "");
      const isAbsolute = /^[a-zA-Z]:[/\\]|^[/\\]/.test(trimmedName);
      const filePath = isAbsolute ? trimmedName : `${normalizedCwd}/${trimmedName.replace(/^[/\\]+/, "")}`;

      await invoke("fs_write_text", { path: filePath, content: savingBlock.code });
      if (!mountedRef.current) return;
      useSessions.getState().openPreview(filePath, "row");
      const savedId = savingBlock.id;
      setSavingBlock(null);
      setSaveError(null);
      setSavedFileId(savedId);
      scheduleFeedback(() => setSavedFileId(null), 2500);
    } catch (e: any) {
      if (mountedRef.current) {
        setSaveError(`Lỗi khi lưu file: ${e?.message || String(e)}`);
      }
    }
  };

  const copyToClipboard = (text: string, id: string) => {
    writeClipboardText(text)
      .then(() => {
        if (!mountedRef.current) return;
        setCopiedId(id);
        scheduleFeedback(() => setCopiedId(null), 2000);
      })
      .catch(() => {});
  };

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

  const renderMessageContent = (content: string, msgId: string) => {
    const parts = parseAiMessage(content);

    return parts.map((part, index) => {
      if (part.type === "code") {
        const { lang, code } = part;
        const blockId = `${msgId}_b${index}`;

        return (
          <div key={index} className="ai-code-block">
            <div className="ai-code-header">
              <span className="ai-code-lang">{lang || "code"}</span>
              <div className="ai-code-actions">
                <button
                  type="button"
                  className="ai-action-btn"
                  title="Copy code"
                  onClick={() => copyToClipboard(code, blockId)}
                >
                  {copiedId === blockId ? <Check size={12} /> : <Copy size={12} />}
                  <span>{copiedId === blockId ? "Copied" : "Copy"}</span>
                </button>
                <button
                  type="button"
                  className="ai-action-btn"
                  title="Chạy lệnh trong Terminal"
                  onClick={() => runCommandInTerminal(code, blockId)}
                >
                  {ranCmdId === blockId ? <Check size={12} /> : <Play size={12} />}
                  <span>{ranCmdId === blockId ? "Sent" : "Run in Terminal"}</span>
                </button>
                <button
                  type="button"
                  className="ai-action-btn"
                  title="Lưu thành file và mở trong Workspace"
                  onClick={() => openSaveSnippetPrompt(code, blockId, lang)}
                >
                  {savedFileId === blockId ? <Check size={12} /> : <FilePlus size={12} />}
                  <span>{savedFileId === blockId ? "Saved" : "Save to File"}</span>
                </button>
              </div>
            </div>
            {savingBlock?.id === blockId && (
              <div className="ai-save-bar">
                <div className="ai-save-row">
                  <input
                    ref={saveInputRef}
                    type="text"
                    className="ai-save-input"
                    value={saveFileName}
                    placeholder="snippet.txt"
                    onChange={(e) => setSaveFileName(e.target.value)}
                    onKeyDown={(e) => {
                      if (e.key === "Enter") {
                        e.preventDefault();
                        void confirmSaveSnippet();
                      } else if (e.key === "Escape") {
                        e.preventDefault();
                        setSavingBlock(null);
                        setSaveError(null);
                      }
                    }}
                  />
                  <button type="button" className="ai-action-btn primary" onClick={() => void confirmSaveSnippet()}>
                    Save
                  </button>
                  <button
                    type="button"
                    className="ai-action-btn"
                    onClick={() => {
                      setSavingBlock(null);
                      setSaveError(null);
                    }}
                  >
                    Cancel
                  </button>
                </div>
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
          {renderTextBlocks(part.blocks, `${msgId}_t${index}`)}
        </div>
      );
    });
  };

  const headerActions: HeadAction[] = [
    {
      id: "config",
      label: "AI Settings",
      inline: true,
      icon: <Settings size={13} />,
      onClick: () => setShowConfig((s) => !s),
    },
    {
      id: "clear",
      label: "Clear chat",
      icon: <Trash2 size={13} />,
      onClick: () =>
        setMessages([
          {
            id: "welcome",
            role: "assistant",
            content: "Đã làm mới cuộc trò chuyện. Tôi có thể giúp gì cho bạn?",
            timestamp: Date.now(),
          },
        ]),
    },
  ];

  return (
    <div className="panel ai-panel">
      <PanelHeader
        panelKey={panelKey}
        kind="preview"
        icon={<Sparkles size={14} />}
        title="BinBox AI Agent"
        subtitle="Intelligent Workspace Assistant"
        chips={
          <>
            <span className="chip ok">
              {config.apiKey ? config.model : "Local / Offline Mode"}
            </span>
          </>
        }
        actions={headerActions}
      />

      {showConfig && (
        <div className="ai-config-drawer">
          <div className="ai-config-header">
            <h4>Cấu hình AI Model & Provider</h4>
            <button className="ai-close-btn" onClick={() => setShowConfig(false)}>
              <X size={14} />
            </button>
          </div>
          <div className="ai-config-field">
            <label>API Endpoint (OpenAI-compatible / Ollama):</label>
            <input
              type="text"
              value={config.endpoint}
              placeholder="http://localhost:11434/v1"
              onChange={(e) => setConfig({ ...config, endpoint: e.target.value })}
            />
          </div>
          <div className="ai-config-field">
            <label htmlFor={`ai-key-${panelKey}`}>API Key (để trống nếu dùng Ollama local):</label>
            <div className="ai-key-input-row">
              <input
                id={`ai-key-${panelKey}`}
                type={showApiKey ? "text" : "password"}
                value={config.apiKey}
                placeholder="sk-..."
                onChange={(e) => setConfig({ ...config, apiKey: e.target.value })}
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
            <span className="ai-config-hint">Key chỉ lưu trong phiên làm việc hiện tại.</span>
          </div>
          <div className="ai-config-field">
            <label>Tên Model:</label>
            <input
              type="text"
              value={config.model}
              placeholder="llama3, gpt-4o-mini, deepseek-coder..."
              onChange={(e) => setConfig({ ...config, model: e.target.value })}
            />
          </div>
        </div>
      )}

      <div className="ai-chat-body">
        <div className="ai-messages-list">
          {messages.map((m) => (
            <div key={m.id} className={`ai-message ${m.role}`}>
              <div className="ai-avatar">
                {m.role === "assistant" ? <Bot size={15} /> : "You"}
              </div>
              <div className="ai-bubble">{renderMessageContent(m.content, m.id)}</div>
            </div>
          ))}
          {loading && (
            <div className="ai-message assistant">
              <div className="ai-avatar">
                <Bot size={15} />
              </div>
              <div className="ai-bubble ai-typing">
                <RefreshCw size={13} className="spin" /> Đang suy nghĩ và xử lý...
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
                className="ai-quick-chip"
                onClick={() => handleSend(qa.prompt)}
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
            placeholder="Nhập yêu cầu cho AI (ví dụ: 'Hãy tạo câu lệnh build dự án')..."
            rows={1}
            value={input}
            onChange={(e) => setInput(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter" && !e.shiftKey) {
                e.preventDefault();
                handleSend();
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
              onClick={() => handleSend()}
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
