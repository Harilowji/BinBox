// Unit tests for real src/terminal/links.ts (registerFileLinkProvider)
import assert from "node:assert/strict";
import { build } from "esbuild";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { pathToFileURL } from "node:url";

console.log("=== KIEM TRA TERMINAL LINK PROVIDER (real src/terminal/links.ts) ===");

function makeBufferLine(text) {
  // Build xterm-compatible cells, treating CJK characters (U+4E00..U+9FFF) as 2-cell wide glyphs.
  const cells = [];
  for (const ch of text) {
    const code = ch.codePointAt(0) ?? 0;
    const isWide = code >= 0x4e00 && code <= 0x9fff;
    cells.push({ getWidth: () => (isWide ? 2 : 1), getChars: () => ch });
    if (isWide) {
      cells.push({ getWidth: () => 0, getChars: () => "" });
    }
  }
  return {
    length: cells.length,
    translateToString: () => text,
    getCell: (i) => cells[i],
  };
}

const dir = mkdtempSync(join(tmpdir(), "binbox-links-check-"));
try {
  const out = join(dir, "links.mjs");
  await build({
    entryPoints: ["src/terminal/links.ts"],
    bundle: true,
    format: "esm",
    platform: "node",
    outfile: out,
    logLevel: "warning",
  });
  const { registerFileLinkProvider } = await import(pathToFileURL(out).href);

  const lines = [
    "File written to D:\\Code\\Project\\noname\\bench\\throughput.png successfully.",
    "Error at src/pty/session.rs:84:12",
    "Check [PROJECT_CONTEXT.md](PROJECT_CONTEXT.md) and patch.diff",
    "Running cargo test --release with 12 threads",
    "Local: http://localhost:1420/src/App.tsx and README.md",
    "中文 src/main.ts",
  ];

  let registeredProvider = null;
  const fakeTerm = {
    buffer: {
      active: {
        getLine: (idx) => (lines[idx] !== undefined ? makeBufferLine(lines[idx]) : undefined),
      },
    },
    registerLinkProvider: (provider) => {
      registeredProvider = provider;
      return { dispose() {} };
    },
  };

  const openedUrls = [];
  registerFileLinkProvider(fakeTerm, "D:\\BinBox", () => {}, (url) => openedUrls.push(url));
  assert.ok(registeredProvider, "registerFileLinkProvider must register a provider");

  const query = (lineNum) => {
    let result;
    registeredProvider.provideLinks(lineNum, (links) => {
      result = links;
    });
    return result;
  };

  // Case 1: Windows absolute path
  const l1 = query(1);
  assert.deepEqual(l1.map((l) => l.text), ["D:\\Code\\Project\\noname\\bench\\throughput.png"]);

  // Case 2: Relative path with line:col info
  const l2 = query(2);
  assert.deepEqual(l2.map((l) => l.text), ["src/pty/session.rs"]);

  // Case 3: Markdown links and diffs
  const l3 = query(3);
  assert.deepEqual(l3.map((l) => l.text), ["PROJECT_CONTEXT.md", "PROJECT_CONTEXT.md", "patch.diff"]);

  // Case 4: No false positives on normal terminal output
  assert.equal(query(4), undefined);

  // Case 5: Localhost URL wins over overlapping path suffix (.tsx), separate README.md still detected
  const l5 = query(5);
  assert.deepEqual(l5.map((l) => l.text), ["http://localhost:1420/src/App.tsx", "README.md"]);
  // Plain click without Ctrl/Meta must NOT open URL
  l5[0].activate({ ctrlKey: false, metaKey: false }, l5[0].text);
  assert.equal(openedUrls.length, 0);
  // Ctrl+click MUST open URL
  l5[0].activate({ ctrlKey: true, metaKey: false }, l5[0].text);
  assert.deepEqual(openedUrls, ["http://localhost:1420/src/App.tsx"]);

  // Case 6: Wide CJK characters shift cell columns accurately (2 CJK chars = 4 cells + 1 space = col 6)
  const l6 = query(6);
  assert.equal(l6.length, 1);
  assert.equal(l6[0].text, "src/main.ts");
  assert.equal(l6[0].range.start.x, 6, "2-column CJK glyphs must offset link start column to 6");
  assert.equal(l6[0].range.end.x, 16);

  console.log("PASS: Real terminal link provider paths, URL overlap, Ctrl-click guard, and CJK column mapping passed!");
} finally {
  rmSync(dir, { recursive: true, force: true });
}
