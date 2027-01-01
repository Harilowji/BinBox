<div align="center">
  <img src="assets/brand/binbox-studio-banner.png" alt="BinBox Studio" width="500" />
  <br />

  # BinBox Studio

  **A hardware-accelerated tiling workspace on Windows — engineered for developers and autonomous AI agents.**

  [![Release](https://img.shields.io/github/v/release/Harilowji/BinBox?style=for-the-badge&logo=github&logoColor=white&labelColor=0d1527&color=818cf8)](https://github.com/Harilowji/BinBox/releases/tag/v0.2.7)
  [![Platform](https://img.shields.io/badge/Platform-Windows%2011%20%7C%2010%20x64-38bdf8?style=for-the-badge&logo=windows11&logoColor=white&labelColor=0d1527)](https://github.com/Harilowji/BinBox/releases/tag/v0.2.7)
  [![Stack](https://img.shields.io/badge/Tauri%202-Rust%20%2B%20React%2019-f97316?style=for-the-badge&logo=rust&logoColor=white&labelColor=0d1527)](https://tauri.app/)
  [![License](https://img.shields.io/badge/License-MIT-c084fc?style=for-the-badge&logo=opensourceinitiative&logoColor=white&labelColor=0d1527)](LICENSE)

  <br />

  <a href="https://github.com/Harilowji/BinBox/releases/download/v0.2.7/BinBox.Studio_0.2.7_x64-setup.exe">
    <img src="https://img.shields.io/badge/⚡_Download_Setup_(.exe)_v0.2.7-2563eb?style=for-the-badge&logo=windows11&logoColor=white" height="38" alt="Download BinBox Studio v0.2.7 EXE" />
  </a>
  <a href="https://github.com/Harilowji/BinBox/releases/download/v0.2.7/BinBox.Studio_0.2.7_x64_en-US.msi">
    <img src="https://img.shields.io/badge/📦_Download_Installer_(.msi)_v0.2.7-0f766e?style=for-the-badge&logo=windows&logoColor=white" height="38" alt="Download BinBox Studio v0.2.7 MSI" />
  </a>
  <a href="https://github.com/Harilowji/BinBox/releases">
    <img src="https://img.shields.io/badge/All_Releases-475569?style=for-the-badge&logo=github&logoColor=white" height="38" alt="All Releases" />
  </a>

  <br /><br />

  <a href="assets/demo/tethys-demo.mp4">
    <img src="assets/demo/tethys-demo.webp" alt="BinBox Studio interactive tiling demo" width="100%" />
  </a>
</div>

<div align="center">
  <img src="assets/dividers/divider-mini.svg" width="340" alt="" />
</div>

## Overview

Modern agentic development breaks the single-terminal model. When CLI agents (`claude`, `codex`, `antigravity`, `aider`) edit source trees, stream shell commands, and spin up local dev servers simultaneously, jumping across overlapping Windows windows kills focus.

**BinBox Studio** brings deterministic Linux-style Binary Space Partitioning (BSP) tiling natively to Windows 10/11 — combining a **WebGL ConPTY terminal** (OSC 133 semantic command blocks & OSC 7 CWD tracking), **built-in code editor & multi-format previewer**, **native WebView2 browser surface**, **Rust loopback local AI assistant**, and **Material You / Wallpaper Engine dynamic glass theming** inside a single near-zero-idle-CPU desktop runtime.

## Download & Installation

| Package | Format | Arch | Direct Download |
| :--- | :---: | :---: | :--- |
| **BinBox Studio NSIS Setup (Recommended)** | `.exe` | x64 | [**`BinBox.Studio_0.2.7_x64-setup.exe`**](https://github.com/Harilowji/BinBox/releases/download/v0.2.7/BinBox.Studio_0.2.7_x64-setup.exe) |
| **Windows Enterprise MSI Package** | `.msi` | x64 | [**`BinBox.Studio_0.2.7_x64_en-US.msi`**](https://github.com/Harilowji/BinBox/releases/download/v0.2.7/BinBox.Studio_0.2.7_x64_en-US.msi) |
| **Release Notes & Checksums** | GitHub | x64 | [**View Release `v0.2.7`**](https://github.com/Harilowji/BinBox/releases/tag/v0.2.7) |

### One-Line PowerShell Install

```powershell
Invoke-WebRequest -Uri "https://github.com/Harilowji/BinBox/releases/download/v0.2.7/BinBox.Studio_0.2.7_x64-setup.exe" -OutFile "$env:TEMP\BinBoxStudio-Setup.exe"; Start-Process "$env:TEMP\BinBoxStudio-Setup.exe"
```

> **System Requirements:** Windows 10 (1809+) or Windows 11 (x64) with Microsoft Edge WebView2 Runtime (preinstalled on modern Windows).

<img src="assets/dividers/divider.svg" width="100%" alt="" />

## Visual Feature Tour

### 1. Binary Tiling Canvas & Multi-Workspace Flow

Split panels dynamically in **Spiral**, **Dwindle (Longest Side)**, or **Manual** layouts, drag headers to swap tiles, resize splitters smoothly, and isolate parallel projects across instant `Alt+1..9` workspaces with an anti-occlusion auto-hide Dock.

<p align="center">
  <img src="assets/screenshots/02-tiling-multi-panel.png" alt="4-Panel 2K Tiling Layout: Terminal, System Telemetry, File Explorer, and Code Preview" width="100%" />
</p>

<table>
  <tr>
    <td width="50%" valign="top">
      <img src="assets/screenshots/01-hero-workspace.png" alt="Hero Glass Dashboard, Titlebar, and Floating Dock" width="100%" />
      <p align="center"><b>Hero Glass Dashboard</b> — Instant launchpad with live clock, recent project history, shortcut HUD, and floating glass Dock.</p>
    </td>
    <td width="50%" valign="top">
      <img src="assets/screenshots/10-workspace-dock-menu.png" alt="Multi-Workspace Switching, Floating Dock, and Native Context Menu" width="100%" />
      <p align="center"><b>Multi-Workspace &amp; Context Actions</b> — Instant <code>Alt+2</code> workspace switching, auto-hide Dock reveal, and context-aware right-click actions.</p>
    </td>
  </tr>
</table>

---

### 2. WebGL Terminal (OSC 133 / OSC 7) & Built-in Editor, Markdown & Git Diff

Hardware-accelerated `xterm.js` WebGL rendering backed by native Windows **ConPTY** with automatic PowerShell prompt injection: live `0 · ok` / `exit N` **OSC 133** chips, `Ctrl+↑/↓` block jumping, **OSC 7** working-directory sync, and `Ctrl+Click` file/line opening directly into the side-by-side Code Editor or Diff/Markdown viewer.

<table>
  <tr>
    <td width="50%" valign="top">
      <img src="assets/screenshots/03-terminal-osc133.png" alt="WebGL Terminal with OSC 133 Exit Code Chip and OSC 7 Working Directory" width="100%" />
      <p align="center"><b>WebGL ConPTY Terminal</b> — Sub-frame glyph rendering, automatic OSC 133 exit-status chips, and live OSC 7 path tracking.</p>
    </td>
    <td width="50%" valign="top">
      <img src="assets/screenshots/04-explorer-code-editor.png" alt="File Explorer and Built-in Code Editor with Line Numbers and Saved Badge" width="100%" />
      <p align="center"><b>Explorer &amp; Atomic Code Editor</b> — Fast directory filtering, line-numbered editing, CRLF/LF preservation, and atomic <code>Ctrl+S</code> writes.</p>
    </td>
  </tr>
</table>

<p align="center">
  <img src="assets/screenshots/09-markdown-git-diff.png" alt="Multi-Format Preview: Rendered Markdown and Unified Git Diff with Dual Line Numbers" width="100%" />
  <br />
  <sub><b>Multi-Format Live Preview</b> — Sanitized GitHub-style Markdown rendering alongside dual-numbered green/red unified Git Diff inspection.</sub>
</p>

---

### 3. Local AI Assistant (Rust Loopback SSE Proxy) & Zero-Glitch Native WebView2

Stream responses directly from **LM Studio**, **Ollama**, or **OpenAI-compatible** endpoints through a Rust loopback SSE proxy (bypassing browser CORS, stripping `<think>` blocks cleanly across UTF-8 chunk boundaries, and executing snippets in your active Terminal with **1 click**). Browse documentation in a pooled **Native WebView2** surface engineered with reference-counted z-order blockers so overlays like `CommandPalette` (`Ctrl+K`) always float cleanly on top.

<table>
  <tr>
    <td width="50%" valign="top">
      <img src="assets/screenshots/05-ai-local-qwen.png" alt="Local AI Assistant running Qwen3.5-9B via LM Studio with 1-Click Run in Terminal" width="100%" />
      <p align="center"><b>Local AI Assistant (<code>qwen/qwen3.5-9b</code>)</b> — Zero-CORS Rust streaming proxy, <code>reasoning_effort: "none"</code>, 1-click <b>Run in Terminal</b> &amp; atomic <b>Save to File</b>.</p>
    </td>
    <td width="50%" valign="top">
      <img src="assets/screenshots/06-native-webview-palette.png" alt="Native WebView2 Browser Surface with Command Palette Floating Cleanly Above" width="100%" />
      <p align="center"><b>Native WebView2 + Modal Z-Order Guard</b> — Real Chromium rendering without iframe blocks, automatically yielding z-order to <code>Ctrl+K</code> overlays.</p>
    </td>
  </tr>
</table>

---

### 4. Material You / Wallpaper Engine Theme, 5-Page Settings & WASAPI Audio Visualizer

Extract dynamic **Material 3 HCT** tonal palettes straight from your Windows wallpaper or active **Wallpaper Engine** scene, or pick from 6 curated presets (**Deep Ocean**, **Sakura Mist**, **Dracula Neon**, **Nordic Frost**, **Cyber Monokai**, **Obsidian Minimal**) in **Flat** or **Cyber Glass** mode — complete with real-time system telemetry and a WASAPI loopback audio waveform.

<table>
  <tr>
    <td width="50%" valign="top">
      <img src="assets/screenshots/07-settings-themes.png" alt="5-Page Settings Modal with Material You Palette Engine and Curated Presets" width="100%" />
      <p align="center"><b>5-Page Live Settings &amp; HCT Engine</b> — Instant persistence across Display &amp; Wallpaper, Colors &amp; Presets, Terminal, Workspace, and Shortcuts.</p>
    </td>
    <td width="50%" valign="top">
      <img src="assets/screenshots/08-system-audio-wave.png" alt="System Telemetry Panel and Real-Time WASAPI Audio Waveform Visualizer" width="100%" />
      <p align="center"><b>Sysfetch Telemetry &amp; Audio Waveform</b> — Live CPU/RAM bars and Condvar-gated WASAPI loopback visualizer that sleeps at <code>0.00%</code> CPU when hidden.</p>
    </td>
  </tr>
</table>

<img src="assets/dividers/divider.svg" width="100%" alt="" />

## Verified Architecture & v0.2.7 Performance Benchmarks

BinBox Studio keeps a flat React host tree so PTY sessions and WebGL contexts survive arbitrary BSP splits/swaps without remounting, while offloading heavy I/O and OS integration to Rust.

```text
┌──────────────────────────────────────────────────────────────────────────────┐
│  React 19 + Zustand + Material 3 HCT + xterm.js WebGL (Flat Tile Host)       │
│  ├─ BSP Tree Engine (Spiral / Dwindle / Manual, Snap, Drag-Swap, Workspaces) │
│  ├─ Surface Blocker Ref-Counter (CommandPalette / Settings / Menus > WebView)│
│  └─ Semantic Terminal (OSC 133 Command Blocks, OSC 7 CWD, Smart File Links)  │
└──────────────────────────────────────┬───────────────────────────────────────┘
                                       │ Tauri 2 Typed IPC & Streaming Channels
┌──────────────────────────────────────▼───────────────────────────────────────┐
│  Rust Native Core (app/src-tauri)                                            │
│  ├─ ConPTY Session Manager (UTF-8 chunk-safe reader, JobObject child cleanup)│
│  ├─ Loopback AI Proxy (SSE streaming, UTF-8 boundary buffer, path hardening) │
│  ├─ Native WebView2 Pool (LRU surface eviction, LOW memory target on park)   │
│  └─ Wallpaper Engine Watcher & Condvar-Gated WASAPI Loopback Audio Capture   │
└──────────────────────────────────────────────────────────────────────────────┘
```

### Measured Runtime Benchmarks (Windows 11 26H2, 2560×1600)

| Metric | Measured Value (`v0.2.7`) | Engineering Mechanism |
| :--- | :--- | :--- |
| **Idle CPU Usage** | **`0.00% – 0.03%`** | `Condvar` `ActiveGate` parks WASAPI audio & sysfetch threads completely when hidden/minimized |
| **Minimized WebView2 Working Set** | **`579 MB → 76.5 MB` (`-86.8%`)** | Automatic `ICoreWebView2_19` `MEMORY_USAGE_TARGET_LEVEL_LOW` + background timer suspension |
| **Orphan PTY / Child Process Leaks** | **`0` leaked processes** | Win32 `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` + bounded channel drain on panel close |
| **WCAG Contrast Compliance** | **`≥ 5.28 : 1` across all schemes** | Automated `check-theme.mjs` verification across Dark/Light Material 3 HCT schemes |

<img src="assets/dividers/divider.svg" width="100%" alt="" />

## Local AI Quick Setup (LM Studio & Ollama)

Connect BinBox Studio's built-in **AI Agent** panel to local models in 3 steps with zero cloud cost and zero CORS setup:

1. **Start your local server:**
   - **LM Studio:** Load a model (e.g. `qwen/qwen3.5-9b`) and start the Local Server on `http://127.0.0.1:1234/v1`.
   - **Ollama:** Run `ollama serve` (`http://localhost:11434/v1`) and pull a coding model (e.g. `ollama pull qwen2.5-coder:7b`).
2. **Configure `AiPanel`:** Open **AI Agent** (`Ctrl+K` → *Open AI Agent Assistant*), click **AI Settings**, set **API Endpoint** (`http://127.0.0.1:1234/v1` or `http://localhost:11434/v1`), enter the **Model** name, set **Reasoning Effort** to `none` (disables `<think>` latency for instant command generation), and leave **API Key** blank.
3. **Execute & Save in 1 Click:** Click **Run in Terminal** on any generated shell block to dispatch it directly into your active ConPTY terminal, or click **Save to File** to atomically write and preview the file (with automatic UNC/ADS path hardening and overwrite confirmation).

<img src="assets/dividers/divider.svg" width="100%" alt="" />

## Essential Keyboard Shortcuts

| Shortcut | Action |
| :--- | :--- |
| <kbd>Ctrl</kbd> + <kbd>K</kbd> / <kbd>Ctrl</kbd> + <kbd>Shift</kbd> + <kbd>P</kbd> | Open Command Palette |
| <kbd>Ctrl</kbd> + <kbd>,</kbd> | Open 5-Page Settings Modal |
| <kbd>Ctrl</kbd> + <kbd>T</kbd> / <kbd>Ctrl</kbd> + <kbd>W</kbd> | Open new Terminal / Close active panel |
| <kbd>Ctrl</kbd> + <kbd>Shift</kbd> + <kbd>E</kbd> / <kbd>O</kbd> | Split & place active panel to the Right / Below |
| <kbd>Ctrl</kbd> + <kbd>Shift</kbd> + <kbd>D</kbd> | Duplicate active panel (preserves live OSC 7 working directory) |
| <kbd>Ctrl</kbd> + <kbd>Tab</kbd> | Cycle focus to next tiled panel |
| <kbd>Win</kbd> + <kbd>← ↑ ↓ →</kbd> *(or <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+Arrows)* | Snap selected panel across the BSP tree |
| <kbd>Alt</kbd> + <kbd>1…9</kbd> / <kbd>Alt</kbd> + <kbd>T</kbd> / <kbd>Alt</kbd> + <kbd>W</kbd> | Jump to Workspace `1..9` / New Workspace / Close Workspace |
| <kbd>Ctrl</kbd> + <kbd>1</kbd> / <kbd>Ctrl</kbd> + <kbd>3</kbd> | Switch to Previous / Next Workspace |
| <kbd>Ctrl</kbd> + <kbd>↑</kbd> / <kbd>Ctrl</kbd> + <kbd>↓</kbd> | Jump between OSC 133 semantic command blocks in Terminal |
| <kbd>Ctrl</kbd> + <kbd>Shift</kbd> + <kbd>A</kbd> | Select all Terminal output *(leaves `Ctrl+A` free for readline/vim/tmux)* |
| <kbd>Ctrl</kbd> + <kbd>Shift</kbd> + <kbd>L</kbd> | Clear Terminal scrollback *(leaves `Ctrl+L` free for shell redraw)* |
| <kbd>Ctrl</kbd> + <kbd>C</kbd> / <kbd>Ctrl</kbd> + <kbd>V</kbd> *(or <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>C/V</kbd>)* | Smart Terminal Copy (copies selection or sends `SIGINT`) & Paste |
| <kbd>Alt</kbd> + <kbd>V</kbd> / <kbd>Ctrl</kbd> + <kbd>Shift</kbd> + <kbd>Alt</kbd> + <kbd>V</kbd> | Paste clipboard image for CLI agents / Save clipboard image path to `%TEMP%` |
| <kbd>Ctrl</kbd> + <kbd>S</kbd> | Atomic Save in Built-in Code Editor |
| <kbd>Ctrl</kbd> + <kbd>Shift</kbd> + <kbd>[</kbd> / <kbd>]</kbd> | Decrease / Increase Terminal background opacity |
| <kbd>F11</kbd> / <kbd>Alt</kbd> + <kbd>Enter</kbd> | Toggle Fullscreen (with edge-reveal Titlebar & Dock) |

<img src="assets/dividers/divider.svg" width="100%" alt="" />

## Build from Source

### Prerequisites

- **Node.js** `v20+` and `npm`
- **Rust** stable toolchain (`rustup`) with Windows C/C++ build tools
- **Microsoft Edge WebView2** Runtime (Windows 10/11)

### Verify, Run & Package

```bash
git clone https://github.com/Harilowji/BinBox.git
cd BinBox/app

# 1. Install frontend dependencies
npm install

# 2. Run all 10 architecture, theme contrast, security, and release invariant checks
npm run check

# 3. Launch live development studio
npm run tauri dev

# 4. Build production Windows installers (.exe & .msi)
npm run tauri build
```

Production bundles are emitted under `app/src-tauri/target/release/bundle/`.

## Project Documentation

- [**Strategic Roadmap (`ROADMAP.md`)**](ROADMAP.md) — Upcoming milestones including `v0.3.0` Agentic MCP Bridge, `v0.4.0` Tabbed Hyper-Tiling, and `v1.0.0`.
- [**Changelog (`CHANGELOG.md`)**](CHANGELOG.md) — Complete release history and engineering notes through `v0.2.7`.
- [**MIT License (`LICENSE`)**](LICENSE) — Open-source licensing terms.

<br />

<div align="center">
  <img src="assets/footers/footer.svg" width="100%" alt="" />
  <br /><br />
  <b>BinBox Studio</b> is open-source software released under the <a href="LICENSE">MIT License</a>.
  <br />
  Engineered by <b>Shadow (<a href="https://github.com/Harilowji">@Harilowji</a>)</b>.
</div>
