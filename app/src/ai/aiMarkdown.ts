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
 * Splits an AI reply into fenced code blocks and structured text blocks.
 */
export function parseAiMessage(content: string): AiMessagePart[] {
  const parts = content.split(/(```[\s\S]*?```)/g);
  const result: AiMessagePart[] = [];

  for (const part of parts) {
    if (!part) continue;
    if (part.startsWith("```") && part.endsWith("```") && part.length >= 6) {
      const rawInner = part.slice(3, -3).replace(/\r\n/g, "\n");
      const firstNl = rawInner.indexOf("\n");
      let lang = "";
      let code = rawInner;
      if (firstNl !== -1) {
        const header = rawInner.slice(0, firstNl).trim();
        if (/^[a-zA-Z0-9_+#.-]+$/.test(header)) {
          lang = header;
          code = rawInner.slice(firstNl + 1);
        }
      }
      code = code.replace(/^\n+|\n+$/g, "");
      result.push({ type: "code", lang, code });
    } else {
      const blocks = parseAiTextBlocks(part);
      if (blocks.length > 0) {
        result.push({ type: "blocks", blocks });
      }
    }
  }

  return result;
}
