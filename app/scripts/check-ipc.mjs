import assert from "node:assert/strict";
import { build } from "esbuild";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { pathToFileURL } from "node:url";

const read = (path) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8");

// 1. Runtime unit tests for safeSubscribe (IPC listen/unlisten race guard) and setRatio reference stability
const dir = mkdtempSync(join(tmpdir(), "ipc-check-"));
try {
  const safeOut = join(dir, "safeListen.mjs");
  await build({
    entryPoints: ["src/utils/safeListen.ts"],
    bundle: true,
    format: "esm",
    platform: "node",
    outfile: safeOut,
    logLevel: "warning",
  });
  const { safeSubscribe } = await import(pathToFileURL(safeOut).href);

  // Case A: Unmount happens BEFORE async listen() promise resolves
  let resolveA;
  let unlistenedA = 0;
  let receivedA = 0;
  let emitA = null;
  const disposeA = safeSubscribe((isDisposed) =>
    new Promise((resolve) => {
      emitA = () => {
        if (!isDisposed()) receivedA += 1;
      };
      resolveA = () => resolve(() => { unlistenedA += 1; });
    }),
  );
  disposeA();
  emitA?.();
  assert.equal(receivedA, 0, "Events emitted after early dispose must be ignored");
  resolveA();
  await Promise.resolve();
  await Promise.resolve();
  assert.equal(unlistenedA, 1, "Unlisten must run automatically when listen() resolves after dispose");

  // Case B: Normal lifecycle + idempotent double-dispose
  let unlistenedB = 0;
  const disposeB = safeSubscribe(() => Promise.resolve(() => { unlistenedB += 1; }));
  await Promise.resolve();
  await Promise.resolve();
  disposeB();
  disposeB();
  assert.equal(unlistenedB, 1, "Unlisten must run once even if cleanup is invoked twice");

  // Case C: Rejected listen() must not throw unhandled rejection
  const disposeC = safeSubscribe(() => Promise.reject(new Error("ipc unavailable")));
  await Promise.resolve();
  disposeC();

  // Case D: setRatio reference stability when ratio is unchanged / clamped
  const treeOut = join(dir, "tree.mjs");
  await build({
    entryPoints: ["src/layout/tree.ts"],
    bundle: true,
    format: "esm",
    platform: "node",
    outfile: treeOut,
    logLevel: "warning",
  });
  const T = await import(pathToFileURL(treeOut).href);
  const split = T.splitAt(T.leaf("p1"), "p1", "row", "p2");
  const clamped = T.setRatio(split, [], 0.01);
  const clampedAgain = T.setRatio(clamped, [], 0.01);
  assert.equal(
    clampedAgain,
    clamped,
    "setRatio must return the same tree reference when clamped ratio does not change",
  );
} finally {
  rmSync(dir, { recursive: true, force: true });
}

// 2. Cross-file static guards for IPC listener disposal & Tiling Canvas re-render isolation
const app = read("src/App.tsx");
const nativeSurface = read("src/web/NativeBrowserSurface.tsx");
const nativeBridge = read("src/web/nativeBrowser.ts");
const bg = read("src/components/BackgroundLayer.tsx");
const preview = read("src/preview/PreviewPanel.tsx");
const ai = read("src/ai/AiPanel.tsx");
const pty = read("src/terminal/usePty.ts");
const osc = read("src/terminal/osc133.ts");
const wave = read("src/system/AsciiAudioWave.tsx");
const tiles = read("src/layout/Tiles.tsx");
const terminalPanel = read("src/terminal/TerminalPanel.tsx");
const themeHook = read("src/theme/useTheme.ts");
const explorer = read("src/explorer/ExplorerPanel.tsx");
const markdown = read("src/preview/MarkdownPreview.tsx");
const hero = read("src/layout/HeroGlassDashboard.tsx");

assert.match(app, /safeSubscribe\([\s\S]*?onDragDropEvent/s, "App drag-drop listener must guard against unmount before Promise resolves");
assert.match(nativeSurface, /const registerUnlisten\s*=/, "NativeBrowserSurface must guard async window listeners against early unmount");
assert.match(nativeBridge, /subscribers\.size === 0/, "subscribeNativeState must release global listener when last web panel closes");
assert.match(bg, /we_set_active.*active:\s*false/, "BackgroundLayer must deactivate Wallpaper Engine watcher on cleanup/switch");
assert.match(preview, /saveStatusTimerRef/, "PreviewPanel must clear save status timers on unmount");
assert.match(preview, /currentPathRef\.current !== savePath/, "PreviewPanel must ignore stale save completions after path switch");
assert.match(explorer, /loadRequestIdRef/, "ExplorerPanel must discard out-of-order fs_list_dir responses");
assert.match(markdown, /__TAURI_INTERNALS__/, "MarkdownPreview must not bypass fs_open_external rejection via window.open in desktop mode");
assert.match(ai, /abortControllerRef/, "AiPanel must abort in-flight LLM requests on unmount");
assert.match(osc, /public dispose\(\)/, "Osc133Tracker must expose dispose() for its OSC handler");
assert.match(wave, /alive = false;/, "AsciiAudioWave must cancel in-flight audio polls on unmount");
assert.match(tiles, /memo\(function PanelHost/, "PanelHost must be memoized to isolate unrelated terminal panes during splitter drag");
assert.match(tiles, /resizing-layout/, "PanelHost FLIP must be disabled while dragging a splitter");
assert.match(terminalPanel, /memo\(function TerminalPanel/, "TerminalPanel must be memoized");
assert.match(themeHook, /useMemo\(\s*\(\) => xtermTheme\(/, "useTheme must memoize xterm theme object to avoid WebGL repaints on layout renders");
assert.match(pty, /lastSentCols/, "usePty must skip redundant pty_resize IPC calls when cols/rows did not change");
assert.match(pty, /const sendBytes = useCallback\(/, "usePty must memoize sendBytes to avoid terminal listener churn");
assert.doesNotMatch(hero, /C:\\\\Users\\\\Shadow|01_My_GitHub_Repos/, "HeroGlassDashboard must not ship hardcoded personal machine paths");

console.log("PASS: IPC listener race guards, cleanup lifecycle, and tiling re-render isolation are verified.");
