import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const read = (path) => readFileSync(new URL(`../${path}`, import.meta.url), "utf8");

const tiles = read("src/layout/Tiles.tsx");
const pty = read("src/terminal/usePty.ts");
const palette = read("src/theme/palette.ts");
const settings = read("src/settings/SettingsModal.tsx");
const backend = read("src-tauri/src/lib.rs");

assert.match(
  tiles,
  /const isTerminal = panel\.type === undefined \|\| panel\.type === "terminal";/,
  "Terminal panels must remain mounted in hidden workspaces",
);
assert.match(
  tiles,
  /const shouldRenderPanel = visible \|\| isTerminal;/,
  "Auxiliary panels must unmount when their workspace is hidden",
);
assert.match(tiles, /\{shouldRenderPanel && \(/, "Panel rendering must use the lifecycle guard");

assert.match(pty, /Math\.max\(1000, Math\.min\(20000,/, "Scrollback must be bounded");
assert.match(pty, /value \?\? 5000/, "Scrollback must default to 5,000 lines");
assert.match(
  pty,
  /termRef\.current\.options\.scrollback = normalizeScrollback\(opts\.scrollback\)/,
  "Running terminals must accept scrollback changes",
);
assert.match(palette, /terminalScrollback: 5000/, "Theme defaults must persist the 5,000-line limit");
assert.match(settings, /id="set-scrollback"/, "Settings must expose the scrollback limit");

assert.match(backend, /WindowEvent::Focused\(focused\)/, "Window focus must update WebView2 memory priority");
assert.match(
  backend,
  /SetMemoryUsageTargetLevel\(target\)/,
  "The native WebView2 memory target must be applied",
);

// Native browser overlay: trần số renderer và mục tiêu bộ nhớ theo trạng thái hiển thị.
const pool = read("src/web/surfacePool.ts");
const webPanel = read("src/web/WebPanel.tsx");
const browserBackend = read("src-tauri/src/browser.rs");

assert.match(pool, /export const MAX_NATIVE_SURFACES = \d+;/, "The native browser pool must have a stated cap");
assert.match(pool, /entries\.size > MAX_NATIVE_SURFACES/, "Exceeding the cap must park a surface");
assert.match(pool, /if \(key === panelKey\) continue;/, "A panel must never evict itself");
assert.match(webPanel, /claimSurfaceSlot\(panelKey/, "Every native surface must take a pool slot");
assert.match(webPanel, /releaseSurfaceSlot\(panelKey\)/, "Closing a panel must give the slot back");
assert.match(
  webPanel,
  /setNativeMemoryTarget\(nativeLabel, hideSurface\)/,
  "A hidden browser panel must drop to the low memory target",
);
assert.match(
  browserBackend,
  /COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW/,
  "The overlay must support the low memory target",
);
assert.doesNotMatch(
  browserBackend,
  /\.TrySuspend\(/,
  "TrySuspend must not be mixed with memory targeting on the same webview",
);
assert.match(
  browserBackend,
  /TETHYS_BROWSER_STATS/,
  "Lifecycle counters must stay behind an environment flag",
);

// Regression guards from v0.2.6 full RAM/CPU/GPU audit
const nativeSurface = read("src/web/NativeBrowserSurface.tsx");
const ptySession = read("src-tauri/src/pty/session.rs");
const audioBackend = read("src-tauri/src/audio.rs");
const audioWave = read("src/system/AsciiAudioWave.tsx");
const hero = read("src/layout/HeroGlassDashboard.tsx");
const appCss = read("src/App.css");
const explorer = read("src/explorer/ExplorerPanel.tsx");
const aiPanel = read("src/ai/AiPanel.tsx");

assert.match(
  backend,
  /sync_app_memory_targets[\s\S]*starts_with\("browser-"\)/s,
  "App blur/minimize must apply WebView2 LOW memory target to browser-* overlays as well as main",
);
assert.doesNotMatch(
  webPanel,
  /\{!nativeReady && \(\s*<iframe/s,
  "WebPanel must not double-load iframe during native startup or mount iframe while parked",
);
assert.match(
  nativeSurface,
  /IDLE_SETTLE_FRAMES[\s\S]*document\.hidden/s,
  "NativeBrowserSurface must settle its rAF loop when idle or hidden",
);
assert.doesNotMatch(
  pty,
  /setInterval\([\s\S]*pty_alive/s,
  "usePty must rely on EOF channel notifications instead of a 1Hz pty_alive poll",
);
assert.match(
  pty,
  /visibilitychange/,
  "usePty must release WebGL contexts when the window is minimized/hidden",
);
assert.match(
  ptySession,
  /sync_channel::<Vec<u8>>\(WRITE_QUEUE_CAP\)/,
  "PTY stdin writer channel must be bounded",
);
assert.match(
  audioBackend,
  /wait_while/,
  "Rust audio/media worker threads must sleep on a Condvar instead of polling every 250ms",
);
assert.doesNotMatch(
  audioBackend,
  /Duration::from_millis\(250\)/,
  "Rust audio/media worker threads must not keep 250ms wake loops",
);
assert.match(
  audioWave,
  /SETTLE_EPSILON[\s\S]*document\.hidden/s,
  "AsciiAudioWave must stop its rAF loop when silent or hidden",
);
assert.match(
  hero,
  /document\.hidden/,
  "HeroGlassDashboard clock must pause when hidden/unfocused",
);
assert.doesNotMatch(
  appCss,
  /backdrop-filter:[^;]*!important/,
  "App.css must not use !important backdrop-filter that bypasses .effects-off and .surface-flat",
);
assert.match(
  appCss,
  /\.app\.surface-flat \.panel\.terminal-panel::before\s*\{\s*display:\s*none/s,
  "Flat mode must suppress the 100vwx100vh terminal glass noise pseudo-element",
);
assert.match(
  explorer,
  /MAX_THUMB_BYTES[\s\S]*MAX_NAV_HISTORY/s,
  "ExplorerPanel must bound navigation history and skip decoding huge images for 28px thumbnails",
);
assert.match(
  aiPanel,
  /MAX_AI_MESSAGES/,
  "AiPanel must bound in-memory message history",
);

console.log(
  "PASS: hidden-panel lifecycle, scrollback bounds, WebView2 memory targeting, idle loop guards, and the native browser pool are guarded.",
);
