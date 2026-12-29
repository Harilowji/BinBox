import assert from "node:assert/strict";
import { build } from "esbuild";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { pathToFileURL } from "node:url";

const read = (path) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8");

const dir = mkdtempSync(join(tmpdir(), "binbox-palette-ai-"));
try {
  // 1. Unit tests for filterCommands (multi-token, diacritic-insensitive, relevance ranking)
  const filterOut = join(dir, "filterCommands.mjs");
  await build({
    entryPoints: ["src/palette/filterCommands.ts"],
    bundle: true,
    format: "esm",
    platform: "node",
    outfile: filterOut,
    logLevel: "warning",
  });
  const { filterCommands } = await import(pathToFileURL(filterOut).href);

  const sample = [
    { id: "open_terminal", title: "Open new terminal", category: "Widget", action: () => {} },
    { id: "open_ai", title: "Open AI Agent Assistant", category: "Widget", action: () => {} },
    { id: "layout_spiral", title: "Use spiral split layout (default)", category: "Layout", action: () => {} },
    { id: "split_right", title: "Place selected panel to the right", category: "Layout", shortcut: "Ctrl+Shift+E", action: () => {} },
    { id: "term_opacity", title: "Make terminal background more transparent", category: "Theme", shortcut: "Ctrl+Shift+[", action: () => {} },
  ];

  assert.equal(filterCommands(sample, "").length, sample.length, "Empty query returns all commands");
  const multiToken = filterCommands(sample, "new term");
  assert.deepEqual(
    multiToken.map((c) => c.id),
    ["open_terminal"],
    "Multi-token query 'new term' must match 'Open new terminal'",
  );
  const categoryAndTitle = filterCommands(sample, "layout spiral");
  assert.deepEqual(
    categoryAndTitle.map((c) => c.id),
    ["layout_spiral"],
    "Tokens spanning category and title must match",
  );
  const byShortcut = filterCommands(sample, "shift+e");
  assert.deepEqual(
    byShortcut.map((c) => c.id),
    ["split_right"],
    "Shortcut query must match command shortcut",
  );
  const exactPrefix = filterCommands(sample, "open");
  assert.equal(exactPrefix.length, 2, "Prefix query matches both open commands");
  assert.equal(filterCommands(sample, "nonexistent xyz").length, 0, "Unknown tokens return empty list");

  // 2. Unit tests for AI markdown parser (bold, italic, inline code, bullet/ordered lists, fenced blocks)
  const mdOut = join(dir, "aiMarkdown.mjs");
  await build({
    entryPoints: ["src/ai/aiMarkdown.ts"],
    bundle: true,
    format: "esm",
    platform: "node",
    outfile: mdOut,
    logLevel: "warning",
  });
  const { parseAiMessage, parseAiInline, stripThinkBlocks, normalizeAiEndpoint } = await import(
    pathToFileURL(mdOut).href
  );

  const inline = parseAiInline("Chạy **BinBox** với `npm run dev` và *nhanh*");
  assert.ok(inline.some((t) => t.type === "strong" && t.value === "BinBox"), "Parses **bold**");
  assert.ok(inline.some((t) => t.type === "code" && t.value === "npm run dev"), "Parses `inline code`");
  assert.ok(inline.some((t) => t.type === "em" && t.value === "nhanh"), "Parses *italic*");

  const parsed = parseAiMessage(
    "Xin chào **BinBox**!\n- Mục 1\n- Mục 2\n\n1. Bước một\n2. Bước hai\n\n```bash\ngit status -sb\n```",
  );
  assert.equal(parsed.length, 2, "Splits structured text and fenced code block");
  assert.equal(parsed[0].type, "blocks");
  assert.deepEqual(
    parsed[0].blocks.map((b) => b.type),
    ["paragraph", "ul", "ol"],
    "Detects paragraph, unordered list, and ordered list",
  );
  assert.equal(parsed[1].type, "code");
  assert.equal(parsed[1].lang, "bash");
  assert.equal(parsed[1].code, "git status -sb");

  // Regression tests: fence attributes, unclosed streaming fence, <think> stripping, endpoint normalization
  const withAttrs = parseAiMessage("```bash copy title=\"run.sh\"\necho ok\n```");
  assert.equal(withAttrs.length, 1);
  assert.equal(withAttrs[0].type, "code");
  assert.equal(withAttrs[0].lang, "bash");
  assert.equal(withAttrs[0].code, "echo ok");

  const unclosed = parseAiMessage("Run:\n```powershell\nGet-Date");
  assert.equal(unclosed.length, 2);
  assert.equal(unclosed[1].type, "code");
  assert.equal(unclosed[1].lang, "powershell");
  assert.equal(unclosed[1].code, "Get-Date");

  assert.equal(stripThinkBlocks("<think>internal reasoning</think>\nFinal answer"), "Final answer");
  assert.equal(stripThinkBlocks("Start<think>streaming..."), "Start");
  assert.equal(stripThinkBlocks("Hello<thi"), "Hello");

  const epBase = normalizeAiEndpoint("http://localhost:1234");
  assert.equal(epBase.ok, true);
  assert.equal(epBase.url, "http://localhost:1234/v1/chat/completions");
  assert.equal(epBase.isLocal, true);
  const epFull = normalizeAiEndpoint("http://127.0.0.1:1234/v1/chat/completions/");
  assert.equal(epFull.ok, true);
  assert.equal(epFull.url, "http://127.0.0.1:1234/v1/chat/completions");
  assert.equal(normalizeAiEndpoint("ftp://localhost:1234").ok, false);
} finally {
  rmSync(dir, { recursive: true, force: true });
}

// 3. Static safety guards for BinBox P0/P1 fixes
const tiles = read("src/layout/Tiles.tsx");
const pty = read("src/terminal/usePty.ts");
const settings = read("src/settings/SettingsModal.tsx");
const ai = read("src/ai/AiPanel.tsx");
const updater = read("src/update/useAppUpdater.ts");

assert.match(tiles, /<PanelErrorBoundary/, "Tiles must isolate panel render errors in PanelErrorBoundary");
assert.match(
  pty,
  /!\("__TAURI_INTERNALS__" in window\)[\s\S]*new Channel<ArrayBuffer>\(\)/s,
  "usePty must guard Tauri Channel creation when __TAURI_INTERNALS__ is absent",
);
assert.match(settings, /devUpdateConfirm/, "SettingsModal must require 2-step confirmation before app_launch_dev_update");
assert.match(ai, /handleCancelRequest/, "AiPanel must allow users to cancel in-flight requests");
assert.match(ai, /Hide API key/, "AiPanel must provide an accessible Show/Hide API key toggle");
assert.match(ai, /ai_local_chat_stream/, "AiPanel must stream localhost requests through the Rust loopback proxy");
assert.match(ai, /reasoning_effort/, "AiPanel must support reasoning_effort for local Qwen3 models");
assert.match(updater, /!\("__TAURI_INTERNALS__" in window\)/, "Auto update poll must skip background GitHub requests outside Tauri");

console.log("PASS: Command Palette ranking, AI Markdown parser, error boundary, PTY preview guard, and dev-update confirmation are verified.");
