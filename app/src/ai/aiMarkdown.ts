export type AiInlineToken =
  | { type: "text"; value: string }
  | { type: "strong"; value: string }
  | { type: "em"; value: string }
  | { type: "code"; value: string };

export type AiTextBlock =
  | { type: "paragraph"; tokens: AiInlineToken[] }
  | { type: "ul"; items: AiInlineToken[][] }
  | { type: "ol"; items: AiInlineToken[][] };

export type AiMessagePart =
  | { type: "code"; lang: string; code: string }
  | { type: "blocks"; blocks: AiTextBlock[] };

export type NormalizedEndpoint =
  | { ok: true; url: string; isLocal: boolean; protocol: "http:" | "https:" }
  | { ok: false; error: string };

/**
 * Normalizes an OpenAI-compatible base URL into a `/chat/completions` URL.
 * Accepts `http://localhost:1234`, `http://localhost:1234/v1`, or
 * `http://localhost:1234/v1/chat/completions`.
 */
export function normalizeAiEndpoint(raw: string): NormalizedEndpoint {
  const trimmed = raw.trim();
  if (!trimmed) {
    return { ok: false, error: "AI Endpoint không được để trống." };
  }
  let parsed: URL;
  try {
    parsed = new URL(trimmed);
  } catch {
    return { ok: false, error: "Địa chỉ AI Endpoint không hợp lệ (cần bắt đầu bằng http:// hoặc https://)." };
  }
  if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
    return { ok: false, error: "AI Endpoint chỉ hỗ trợ giao thức http:// hoặc https://." };
  }
  const cleanPath = parsed.pathname.replace(/\/+$/, "");
  if (cleanPath.endsWith("/chat/completions")) {
    parsed.pathname = cleanPath;
  } else if (cleanPath === "") {
    parsed.pathname = "/v1/chat/completions";
  } else {
    parsed.pathname = `${cleanPath}/chat/completions`;
  }
  const isLocal = /^(localhost|127\.0\.0\.1|\[::1\]|::1)$/i.test(parsed.hostname);
  return {
    ok: true,
    url: parsed.toString(),
    isLocal,
    protocol: parsed.protocol as "http:" | "https:",
  };
}

/**
 * Removes `<think>...</think>` reasoning blocks (including unclosed streaming tails
 * when a model like Qwen3 starts emitting a reasoning block mid-stream).
 */
export function stripThinkBlocks(raw: string): string {
  if (!raw) return "";
  // 1. Strip all complete <think>...</think> segments (case-insensitive, multiline).
  let cleaned = raw.replace(/<think\b[^>]*>[\s\S]*?<\/think>/gi, "");
  // 2. If an unclosed <think> tag remains (e.g. mid-stream or truncated), hide its tail.
  const openIdx = cleaned.search(/<think\b[^>]*>/i);
  if (openIdx !== -1) {
    cleaned = cleaned.slice(0, openIdx);
  }
  // 3. Also guard against partial opening tag "<thi" at the very end of a stream chunk.
  const partialTag = cleaned.match(/<(?:t|th|thi|thin|think)$/i);
  if (partialTag && partialTag.index !== undefined) {
    cleaned = cleaned.slice(0, partialTag.index);
  }
  return cleaned.replace(/^\s+/, "");
}

/**
 * Parses inline **bold**, *italic*, and `code` spans safely without innerHTML.
 */
export function parseAiInline(text: string): AiInlineToken[] {
  const tokens: AiInlineToken[] = [];
  let remaining = text;

  while (remaining.length > 0) {
    const codeMatch = remaining.match(/^`([^`\n]+)`/);
    if (codeMatch) {
      tokens.push({ type: "code", value: codeMatch[1] });
      remaining = remaining.slice(codeMatch[0].length);
      continue;
    }

    const boldMatch = remaining.match(/^\*\*([^*\n]+)\*\*/);
    if (boldMatch) {
      tokens.push({ type: "strong", value: boldMatch[1] });
      remaining = remaining.slice(boldMatch[0].length);
      continue;
    }

    const italicMatch = remaining.match(/^\*([^*\n]+)\*/);
    if (italicMatch) {
      tokens.push({ type: "em", value: italicMatch[1] });
      remaining = remaining.slice(italicMatch[0].length);
      continue;
    }

    const nextIdx = remaining.search(/[`*]/);
    if (nextIdx === -1) {
      tokens.push({ type: "text", value: remaining });
      break;
    }
    if (nextIdx === 0) {
      tokens.push({ type: "text", value: remaining[0] });
      remaining = remaining.slice(1);
    } else {
      tokens.push({ type: "text", value: remaining.slice(0, nextIdx) });
      remaining = remaining.slice(nextIdx);
    }
  }

  return tokens;
}

export function parseAiTextBlocks(raw: string): AiTextBlock[] {
  const lines = raw.replace(/\r\n/g, "\n").split("\n");
  const blocks: AiTextBlock[] = [];
  let ulItems: AiInlineToken[][] = [];
  let olItems: AiInlineToken[][] = [];

  const flushLists = () => {
    if (ulItems.length > 0) {
      blocks.push({ type: "ul", items: ulItems });
      ulItems = [];
    }
    if (olItems.length > 0) {
      blocks.push({ type: "ol", items: olItems });
      olItems = [];
    }
  };

  for (const line of lines) {
    const trimmed = line.trim();
    if (!trimmed) {
      flushLists();
      continue;
    }

    const ulMatch = trimmed.match(/^[-*+]\s+(.+)$/);
    if (ulMatch) {
      if (olItems.length > 0) flushLists();
      ulItems.push(parseAiInline(ulMatch[1]));
      continue;
    }

    const olMatch = trimmed.match(/^\d+\.\s+(.+)$/);
    if (olMatch) {
      if (ulItems.length > 0) flushLists();
      olItems.push(parseAiInline(olMatch[1]));
      continue;
    }

    flushLists();
    blocks.push({ type: "paragraph", tokens: parseAiInline(trimmed) });
  }

  flushLists();
  return blocks;
}

/**
 * Line-based fenced code block parser.
 * Handles info strings with attributes (e.g. ```bash copy, ```ts title="a.ts"),
 * 4+ backtick fences, and unclosed trailing fences during live streaming.
 */
export function parseAiMessage(content: string): AiMessagePart[] {
  const lines = content.replace(/\r\n/g, "\n").split("\n");
  const result: AiMessagePart[] = [];
  let textBuffer: string[] = [];
  let codeBuffer: string[] = [];
  let inCode = false;
  let fenceChar = "`";
  let fenceLen = 3;
  let codeLang = "";

  const flushText = () => {
    if (textBuffer.length === 0) return;
    const blocks = parseAiTextBlocks(textBuffer.join("\n"));
    if (blocks.length > 0) {
      result.push({ type: "blocks", blocks });
    }
    textBuffer = [];
  };

  const flushCode = () => {
    const code = codeBuffer.join("\n").replace(/^\n+|\n+$/g, "");
    result.push({ type: "code", lang: codeLang, code });
    codeBuffer = [];
    codeLang = "";
    inCode = false;
  };

  for (const line of lines) {
    if (!inCode) {
      const openMatch = line.match(/^\s*(`{3,}|~{3,})(.*)$/);
      if (openMatch) {
        flushText();
        inCode = true;
        fenceChar = openMatch[1][0];
        fenceLen = openMatch[1].length;
        const info = openMatch[2].trim();
        // Take first whitespace-delimited token as language; drop extra fence attributes.
        const firstToken = info.split(/\s+/)[0] ?? "";
        codeLang = /^[a-zA-Z0-9_+#.-]+$/.test(firstToken) ? firstToken : "";
        continue;
      }
      textBuffer.push(line);
    } else {
      const trimmed = line.trim();
      const closeRe = fenceChar === "`" ? new RegExp(`^\`{${fenceLen},}$`) : new RegExp(`^~{${fenceLen},}$`);
      if (closeRe.test(trimmed)) {
        flushCode();
      } else {
        codeBuffer.push(line);
      }
    }
  }

  if (inCode) {
    flushCode();
  } else {
    flushText();
  }

  return result;
}
