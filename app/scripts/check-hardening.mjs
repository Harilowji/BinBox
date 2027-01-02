// Comprehensive runtime & IPC contract hardening tests against real TypeScript modules.
import assert from "node:assert/strict";
import { build } from "esbuild";
import { mkdtempSync, readdirSync, readFileSync, rmSync, statSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { pathToFileURL } from "node:url";

const readRepoFile = (rel) => readFileSync(new URL(`../${rel}`, import.meta.url), "utf8");

function walkFiles(dirPath, exts, out = []) {
  for (const name of readdirSync(dirPath)) {
    const full = join(dirPath, name);
    const st = statSync(full);
    if (st.isDirectory()) walkFiles(full, exts, out);
    else if (exts.some((e) => name.endsWith(e))) out.push(full);
  }
  return out;
}

const dir = mkdtempSync(join(tmpdir(), "binbox-hardening-check-"));
const prevWindow = globalThis.window;

try {
  const bundle = async (entry, name) => {
    const outfile = join(dir, `${name}.mjs`);
    await build({
      entryPoints: [entry],
      bundle: true,
      format: "esm",
      platform: "node",
      outfile,
      logLevel: "warning",
    });
    return import(pathToFileURL(outfile).href);
  };

  // 1. Preview dirty draft store + BOM/EOL preservation (src/preview/dirty.ts)
  const dirty = await bundle("src/preview/dirty.ts", "dirty");
  assert.equal(dirty.editorText("\uFEFFa\r\nb\rc\n"), "a\nb\nc\n");
  assert.equal(dirty.diskText("\uFEFFold\r\nline", "x\ny"), "\uFEFFx\r\ny", "must preserve BOM + CRLF");
  assert.equal(dirty.diskText("old\rline", "x\ny"), "x\ry", "must preserve CR");
  assert.equal(dirty.diskText("old\nline", "x\ny"), "x\ny", "must preserve LF");
  assert.equal(dirty.diskText("single", "x\ny"), "x\ny", "no EOL defaults to LF");

  dirty.setDirty("pv1", { path: "D:\\a.txt", original: "a", text: "b" });
  assert.equal(dirty.getDraft("pv1", "D:\\a.txt")?.text, "b");
  assert.equal(dirty.getDraft("pv1", "D:\\other.txt"), undefined, "draft must not leak across paths");

  let confirmCalls = [];
  let confirmAnswer = false;
  globalThis.window = {
    confirm: (msg) => {
      confirmCalls.push(msg);
      return confirmAnswer;
    },
  };
  assert.equal(dirty.confirmDiscard(["pv1"]), false, "declined confirm must keep draft");
  assert.equal(dirty.getDraft("pv1", "D:\\a.txt")?.text, "b");
  assert.equal(dirty.confirmDiscard(["unrelated"]), true, "clean subset must not prompt");
  confirmAnswer = true;
  assert.equal(dirty.confirmDiscard(["pv1"]), true, "accepted confirm must clear draft");
  assert.equal(dirty.getDraft("pv1", "D:\\a.txt"), undefined);
  assert.equal(confirmCalls.length, 2);

  // 2. AI actions: sendTerminalCommand acknowledgement + snippetWriteArgs path validation
  const aiActions = await bundle("src/ai/aiActions.ts", "aiActions");
  const target = new EventTarget();
  globalThis.window = {
    __TAURI_INTERNALS__: {},
    dispatchEvent: (ev) => target.dispatchEvent(ev),
  };
  const session = {
    panels: [
      { key: "ai1", type: "ai" },
      { key: "t1", type: "terminal" },
    ],
    lastFocusedTerminalKey: "t1",
    split: () => "t_new",
  };
  // Without a listener calling preventDefault(), sendTerminalCommand must return false
  assert.equal(aiActions.sendTerminalCommand(session, "ai1", "git status"), false);
  // With usePty-style listener calling preventDefault(), it must return true with expected detail
  let receivedCmd = null;
  target.addEventListener("binbox:run-command", (ev) => {
    receivedCmd = ev.detail;
    ev.preventDefault();
  });
  assert.equal(aiActions.sendTerminalCommand(session, "ai1", "  git status  "), true);
  assert.deepEqual(receivedCmd, { cmd: "git status", panelKey: "t1" });
  // Outgoing/mismatched workspace panel must be rejected
  assert.equal(aiActions.sendTerminalCommand(session, "ai_other", "git status"), false);
  // Preview mode (no __TAURI_INTERNALS__) must be rejected
  globalThis.window = { dispatchEvent: (ev) => target.dispatchEvent(ev) };
  assert.equal(aiActions.sendTerminalCommand(session, "ai1", "git status"), false);

  // snippetWriteArgs safety
  const okWrite = aiActions.snippetWriteArgs("sub/out.ts", "D:\\Repo\\", "\uFEFFconst x = 1;", null);
  assert.deepEqual(okWrite, { path: "D:\\Repo\\sub\\out.ts", content: "const x = 1;", overwrite: false });
  const okOverwrite = aiActions.snippetWriteArgs("out.ts", "D:\\Repo", "x", "D:\\Repo\\out.ts");
  assert.equal(okOverwrite.overwrite, true);
  assert.throws(() => aiActions.snippetWriteArgs("out.ts", "D:\\Repo2", "x", "D:\\Repo\\out.ts"));
  for (const [name, base] of [
    ["", "D:\\Repo"],
    ["\\evil.txt", "D:\\Repo"],
    ["/evil.txt", "D:\\Repo"],
    ["../escape.txt", "D:\\Repo"],
    ["a/../b.txt", "D:\\Repo"],
    ["file.txt:ads", "D:\\Repo"],
    ["file.txt.", "D:\\Repo"],
    ["dir /file.txt", "D:\\Repo"],
    ["bad\u0007.txt", "D:\\Repo"],
    ["note.txt", "\\\\attacker\\share"],
  ]) {
    assert.throws(() => aiActions.snippetWriteArgs(name, base, "x", null), `must reject (${name}, ${base})`);
  }

  // 3. AiResponse SSE/JSON streaming edge cases (src/ai/aiMarkdown.ts)
  const aiMd = await bundle("src/ai/aiMarkdown.ts", "aiMarkdown");
  const stream = new aiMd.AiResponse();
  const payload =
    'data: {"choices":[{"delta":{"content":"<think>secret"}}]}\n\n' +
    'data: {"choices":[{"delta":{"content":"</think>Hello "}}]}\n\n' +
    'data: {"choices":[{"delta":{"content":"BinBox!"}}]}\n\n' +
    "data: [DONE]\n\n";
  for (const ch of payload) stream.push(ch);
  assert.equal(stream.done, true);
  assert.equal(stream.finish(), "Hello BinBox!");

  const jsonResp = new aiMd.AiResponse();
  jsonResp.push('{"choices":[{"message":{"content":"<think>x</think>Plain JSON"}}]}');
  assert.equal(jsonResp.finish(), "Plain JSON");

  const errResp = new aiMd.AiResponse();
  assert.throws(() => errResp.push('data: {"error":{"message":"model missing"}}\n\n'), /model missing/);

  // 4. Layout snapshot restoration against corrupt/adversarial JSON (src/layout/snapshot.ts)
  const snapshot = await bundle("src/layout/snapshot.ts", "snapshot");
  const legacy = {
    id: "ws_fallback",
    name: "Fallback",
    tree: { kind: "leaf", key: "p_leg" },
    panels: [{ key: "p_leg", type: "terminal" }],
    focused: "p_leg",
  };
  assert.equal(snapshot.restoreWorkspaces(null, legacy)[0].id, "ws_fallback");
  assert.equal(snapshot.restoreWorkspaces("corrupt", legacy)[0].id, "ws_fallback");

  const cyclicNode = { kind: "split", dir: "row", ratio: 0.5 };
  cyclicNode.a = cyclicNode;
  cyclicNode.b = { kind: "leaf", key: "p1" };
  const restored = snapshot.restoreWorkspaces(
    [
      {
        id: "ws_1",
        name: "   ",
        tree: cyclicNode,
        panels: [
          { key: "p1", type: "terminal" },
          { key: "p1", type: "terminal" }, // duplicate
          { key: "../bad", type: "terminal" }, // invalid key
          { key: "pv_no_path", type: "preview" }, // preview missing path must be dropped
          { key: "p2", type: "explorer", path: "D:\\Work" }, // orphaned from cyclic tree -> must be reattached
        ],
        focused: "missing_key",
      },
      { id: "ws_1", name: "Duplicate WS", tree: null, panels: [{ key: "p9", type: "terminal" }] },
    ],
    legacy,
  );
  assert.equal(restored.length, 1, "duplicate workspace ID must be skipped");
  assert.equal(restored[0].name, "Workspace 1");
  assert.deepEqual(restored[0].panels.map((p) => p.key), ["p1", "p2"]);
  assert.equal(restored[0].focused, "p1");
  assert.ok(restored[0].tree, "orphaned panels must be reattached into a valid tree");

  // 5. Geometry calculation & drop zones (src/layout/geometry.ts)
  const geom = await bundle("src/layout/geometry.ts", "geometry");
  const splitTree = {
    kind: "split",
    dir: "row",
    ratio: 0.01,
    a: { kind: "leaf", key: "a" },
    b: { kind: "leaf", key: "b" },
  };
  const layout = geom.computeLayout(splitTree, { x: 0, y: 0, w: 1000, h: 600 });
  assert.equal(layout.rects.get("a").w, geom.MIN_PANEL, "must enforce MIN_PANEL floor");
  assert.equal(layout.gutters.length, 1);
  assert.equal(geom.hitTest(layout, 50, 50), "a");
  assert.equal(geom.hitTest(layout, 500, 50), "b");
  assert.equal(geom.dropZoneFor({ x: 0, y: 0, w: 200, h: 200 }, 100, 100), "center");
  assert.equal(geom.dropZoneFor({ x: 0, y: 0, w: 200, h: 200 }, 10, 100), "left");
  assert.equal(geom.dropZoneFor({ x: 0, y: 0, w: 200, h: 200 }, 195, 100), "right");
  assert.equal(geom.dropZoneFor({ x: 0, y: 0, w: 0, h: 0 }, 0, 0), "center");
  assert.equal(geom.rootZoneFor({ x: 0, y: 0, w: 1000, h: 600 }, 5, 300), "left");
  assert.equal(geom.rootZoneFor({ x: 0, y: 0, w: 1000, h: 600 }, 500, 300), null);

  // 6. Background settings sanitizer (src/store/settings.ts)
  const settings = await bundle("src/store/settings.ts", "settings");
  const norm = settings.normalizeBackground({
    mode: "invalid_mode",
    dimOpacity: 99,
    blurRadius: -10,
    weSyncColors: false,
  });
  assert.equal(norm.mode, "solid");
  assert.equal(norm.dimOpacity, 0.9);
  assert.equal(norm.blurRadius, 0);
  assert.equal(norm.weSyncColors, false);
  assert.equal(settings.normalizeBackground({ dimOpacity: Number.NaN, blurRadius: Number.POSITIVE_INFINITY }).dimOpacity, 0.35);

  // 7. Native browser surface pool LRU + focused protection (src/web/surfacePool.ts)
  const pool = await bundle("src/web/surfacePool.ts", "surfacePool");
  const parked = [];
  for (let i = 1; i <= pool.MAX_NATIVE_SURFACES; i++) {
    pool.claimSurfaceSlot(`w${i}`, () => parked.push(`w${i}`));
  }
  assert.equal(pool.nativeSurfaceCount(), pool.MAX_NATIVE_SURFACES);
  // w1 is oldest, but currently focused -> w2 must be evicted instead!
  pool.claimSurfaceSlot("w5", () => parked.push("w5"), "w1");
  assert.deepEqual(parked, ["w2"], "focused native surface must never be evicted");
  // Touch w3 so w4 becomes oldest un-focused
  pool.touchSurfaceSlot("w3");
  pool.claimSurfaceSlot("w6", () => parked.push("w6"), "w1");
  assert.deepEqual(parked, ["w2", "w4"], "LRU eviction must respect touchSurfaceSlot");
  for (const k of ["w1", "w3", "w5", "w6"]) pool.releaseSurfaceSlot(k);
  assert.equal(pool.nativeSurfaceCount(), 0);

  // 8. surfaceLabel collision safety & Rust label charset parity (src/web/nativeBrowser.ts)
  const nb = await bundle("src/web/nativeBrowser.ts", "nativeBrowser");
  const labels = ["p1", "p_1", "p 1", "p:1", "p.1"].map((k) => nb.surfaceLabel(k));
  assert.equal(new Set(labels).size, labels.length, "distinct panelKeys must yield distinct surface labels");
  for (const l of labels) {
    assert.match(l, /^browser-[a-zA-Z0-9_-]{1,140}$/, `label must satisfy Rust validate_browser_label: ${l}`);
  }

  // 9. SemVer comparator, BinBox beta normalization, and Windows installer asset selection (src/update/useAppUpdater.ts)
  const updater = await bundle("src/update/useAppUpdater.ts", "updater");
  assert.equal(updater.compareSemver("0.2.8", "0.2.7"), 1);
  assert.equal(updater.compareSemver("v0.2.7", "0.2.7"), 0);
  assert.equal(updater.compareSemver("0.2.7", "0.2.7-1"), 1, "stable must outrank numeric prerelease");
  assert.equal(updater.compareSemver("0.2.7", "0.2.7-beta.1"), 1, "stable must outrank beta prerelease");
  assert.equal(updater.compareSemver("0.2.7-beta.2", "0.2.7-beta.1"), 1);
  assert.equal(updater.compareSemver("0.10.0", "0.2.9"), 1);

  assert.equal(updater.isNewerVersion("v0.2.8", "0.2.7"), true);
  assert.equal(updater.isNewerVersion("v0.2.7", "0.2.7"), false);
  assert.equal(updater.isNewerVersion("v0.2.6", "0.2.7"), false);
  assert.equal(updater.isNewerVersion("v0.2.8-beta.1", "0.2.8-1"), false, "numeric MSI beta suffix must match GitHub beta tag");
  assert.equal(updater.isNewerVersion("v0.2.8-beta.2", "0.2.8-1"), true, "newer GitHub beta tag must beat older numeric beta");
  assert.equal(updater.isNewerVersion("v0.2.8", "0.2.8-1"), true, "stable release must beat prerelease");
  assert.equal(updater.isNewerVersion("not-a-version", "0.2.7"), false, "invalid release tag must be rejected");
  assert.equal(updater.isNewerVersion("v0.2.8", ""), false, "empty current version must not trigger update");
  assert.equal(updater.isNewerVersion("v0.2.8", "0.0.0"), false, "fallback 0.0.0 version must not trigger update");

  const baseReleaseUrl = "https://github.com/Harilowji/BinBox/releases/download/v0.2.8";
  const preferredExe = updater.selectWindowsInstallerAsset([
    { name: "BinBox.Studio_0.2.8_arm64-setup.exe", browser_download_url: `${baseReleaseUrl}/BinBox.Studio_0.2.8_arm64-setup.exe` },
    { name: "BinBox.Studio_0.2.8_x64-setup.exe.sig", browser_download_url: `${baseReleaseUrl}/BinBox.Studio_0.2.8_x64-setup.exe.sig` },
    { name: "BinBox.Studio_0.2.8_x64_en-US.msi", browser_download_url: `${baseReleaseUrl}/BinBox.Studio_0.2.8_x64_en-US.msi` },
    { name: "BinBox.Studio_0.2.8_x64-setup.exe", browser_download_url: `${baseReleaseUrl}/BinBox.Studio_0.2.8_x64-setup.exe` },
  ]);
  assert.equal(preferredExe?.name, "BinBox.Studio_0.2.8_x64-setup.exe", "must prefer x64 NSIS setup.exe over arm64 and msi");

  const fallbackMsi = updater.selectWindowsInstallerAsset([
    { name: "BinBox.Studio_0.2.8_arm64_en-US.msi", browser_download_url: `${baseReleaseUrl}/BinBox.Studio_0.2.8_arm64_en-US.msi` },
    { name: "BinBox.Studio_0.2.8_x64_en-US.msi", browser_download_url: `${baseReleaseUrl}/BinBox.Studio_0.2.8_x64_en-US.msi` },
  ]);
  assert.equal(fallbackMsi?.name, "BinBox.Studio_0.2.8_x64_en-US.msi", "must fall back to x64 MSI when setup.exe is absent");

  const rejectedUntrusted = updater.selectWindowsInstallerAsset([
    { name: "BinBox.Studio_0.2.8_x64-setup.exe", browser_download_url: "https://evil.example.com/BinBox.Studio_0.2.8_x64-setup.exe" },
    { name: "BinBox.Studio_0.2.8_x64-setup.exe", browser_download_url: "https://github.com/attacker/BinBox/releases/download/v0.2.8/BinBox.Studio_0.2.8_x64-setup.exe" },
    { name: "latest.json", browser_download_url: `${baseReleaseUrl}/latest.json` },
  ]);
  assert.equal(rejectedUntrusted, null, "must reject untrusted hosts, foreign repos, and non-installer assets");

  const updaterSrc = readRepoFile("src/update/useAppUpdater.ts");
  assert.match(updaterSrc, /cache:\s*["']no-store["']/, "GitHub Releases fetch must disable HTTP cache");

  // 10. Automated Rust <-> TypeScript IPC command parity + Tauri security posture check
  const libRs = readRepoFile("src-tauri/src/lib.rs");
  const handlerMatch = libRs.match(/tauri::generate_handler!\[([\s\S]*?)\]/);
  assert.ok(handlerMatch, "lib.rs must register commands via tauri::generate_handler![]");
  const registeredCmds = new Set(
    handlerMatch[1]
      .split(",")
      .map((s) => s.replace(/\/\/.*$/gm, "").trim())
      .filter(Boolean)
      .map((s) => s.split("::").pop().trim()),
  );

  const srcFiles = walkFiles(new URL("../src", import.meta.url).pathname.replace(/^\/([A-Za-z]:)/, "$1"), [".ts", ".tsx"]);
  const invokeRe = /\binvoke(?:<[^>]*>)?\(\s*["']([a-z0-9_]+)["']/g;
  const missingCmds = [];
  for (const file of srcFiles) {
    const content = readFileSync(file, "utf8");
    let m;
    while ((m = invokeRe.exec(content)) !== null) {
      if (!registeredCmds.has(m[1])) {
        missingCmds.push(`${m[1]} (${file})`);
      }
    }
  }
  assert.deepEqual(missingCmds, [], `Frontend invokes unregistered Rust commands: ${missingCmds.join(", ")}`);

  const capJson = JSON.parse(readRepoFile("src-tauri/capabilities/default.json"));
  assert.ok(!capJson.permissions.includes("opener:default"), "opener:default must remain removed from capabilities");

  const tauriConf = JSON.parse(readRepoFile("src-tauri/tauri.conf.json"));
  const csp = tauriConf.app?.security?.csp ?? "";
  assert.match(csp, /base-uri 'self'/, "CSP must restrict base-uri");
  assert.match(csp, /form-action 'self'/, "CSP must restrict form-action");

  const pkg = JSON.parse(readRepoFile("package.json"));
  assert.equal(pkg.dependencies["@tauri-apps/plugin-opener"], undefined, "unused plugin-opener must stay removed");
  assert.equal(pkg.dependencies["@xterm/addon-search"], undefined, "unused addon-search must stay removed");

  console.log(
    `PASS: Hardening suite passed (dirty drafts, AI actions/SSE, snapshot salvage, geometry, settings, surfacePool, SemVer, and ${registeredCmds.size} Rust<->TS IPC commands verified).`,
  );
} finally {
  if (prevWindow === undefined) delete globalThis.window;
  else globalThis.window = prevWindow;
  rmSync(dir, { recursive: true, force: true });
}
