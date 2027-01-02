# Changelog

All notable changes to Tethys are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project uses [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.2.8] - 2027-01-03

> Security & IPC hardening across Rust backend and frontend panels, hardened GitHub Release auto-updater, and comprehensive runtime/Rust verification suites.

### Added
- **Runtime & IPC Hardening Gate (`scripts/check-hardening.mjs`)**: Automated checks verifying preview dirty drafts & BOM/EOL preservation, AI action/SSE guards, layout snapshot salvage, geometry bounds, native surface LRU/label charset parity, SemVer updater selection, CSP restrictions, and full Rust <-> TypeScript IPC command parity, alongside expanded Rust `core_tests.rs`.

### Changed
- **Backend & Capability Security Hardening**: Hardened `window_cmd.rs`, `fs_cmd.rs`, `browser.rs`, `wallpaper.rs`, `ai_proxy.rs`, `audio.rs`, `pty/`, `watcher.rs`, `system.rs`, and `storage.rs`; tightened CSP with `base-uri 'self'` and `form-action 'self'`; removed unused `opener:default` capability, `@tauri-apps/plugin-opener`, `@xterm/addon-search`, legacy `tailwind.config.js`, and dead `AudioVisualizer.tsx`.

### Fixed
- **Auto-Updater Reliability (`useAppUpdater.ts`)**: Added strict SemVer and numeric beta tag comparison, preferred `x64` NSIS `*-setup.exe` assets with trusted GitHub repository URL validation, disabled HTTP caching (`cache: "no-store"`), and hardened silent install/relaunch handling.

## [0.2.7] - 2026-12-29

> Local AI Rust streaming proxy (LM Studio / Ollama), -86.8% WebView2 idle RAM & 0% idle CPU optimization, WebView2 Z-order/focus/Titlebar fixes, and 2K WCAG UX/UI upgrade (8/8 Visual QA PASS).

### Added
- **Rust Loopback AI Proxy (`ai_proxy.rs`)**: Zero-dependency loopback-only HTTP/1.1 streaming client for LM Studio / Ollama / vLLM, bypassing WebView2 CORS preflight errors, preferring IPv4 `127.0.0.1`, streaming SSE tokens via Tauri `Channel` with instant cancellation, `temperature` & `reasoning_effort` controls, `<think>` block filtering, `lastFocusedTerminalKey` targeting for **Run in Terminal**, and safe overwrite-confirming **Save to File** (blocking UNC/ADS paths).
- **Regression Guards**: Expanded `check-memory.mjs`, `check-palette-ai.mjs`, and Rust integration tests (`core_tests.rs`) covering local AI endpoint normalization, path-write guards, WebView2 memory targets, and idle loop stops.

### Changed
- **RAM / CPU / GPU Efficiency**: Applied `COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW` to both `main` and `browser-*` overlays on blur/minimize (-86.8% WebView2 Working Set, 0.00% idle CPU); replaced 4 Hz audio polling with `Condvar` zero-wakeup gating; switched `NativeBrowserSurface` & `AsciiAudioWave` to demand-driven self-stopping `rAF`; removed 1 Hz `pty_alive` polling via EOF channel framing; capped Explorer thumbnails (512 KB), AI history (100 messages), and editor line gutters (5,000 lines).
- **2K UX/UI Polish**: Upgraded Dark & Light contrast to WCAG >= 4.5:1, synced native `color-scheme` scrollbars, added roving keyboard navigation & squeeze-proof Titlebar grid, responsive `@container` vertical layout for `sysfetch` ASCII logo, keyboard shortcut hints on `HeroGlassDashboard`, and unified Lucide icons.

### Fixed
- **WebView2 Z-Order, Focus & Viewport Clipping**: Added ref-counted `acquireSurfaceBlocker` across `CommandPalette` (including exit animation), `SettingsModal`, `ContextMenu`, `PanelHeader` menus, and panel drag; fixed `CommandPalette` autofocus race (`[isOpen, mounted]`); fixed Titlebar push-offscreen scrolling via `overflow: clip`; fixed React 19 StrictMode dropped AI stream chunks; stripped Windows UTF-8 BOM in `PreviewPanel` and preserved CRLF line endings; fixed `TerminalPanel` shortcut hijacking (`Ctrl+Shift+A/L`), OSC 133 jump target, and GNU `cargo test` `.rsrc` manifest linking.

## [0.2.6] - 2026-12-04

> Native "Restart to update" workflow and `agy-clipboard-paster` (`Alt+V` -> `[#image-N] `) terminal image paste support.

### Added
- **Restart to Update Button**: Added shared `useAppUpdater` store with automatic GitHub Release fallback, a **"Restart to update"** pill button in `Titlebar`, synchronized status in `SettingsModal`, and silent installer + relaunch (`app_download_and_install_update`).
- **Native `agy` Image Paste (`Alt+V`)**: Added `app_clipboard_save_agy_image` supporting Windows Clipboard `PNG`, `CF_HDROP` image files, and `CF_BITMAP`, compressing images to `%USERPROFILE%\clipboard_temp_<N>.jpg` and inserting `[#image-N] ` into the active terminal prompt (`Alt+V` or context menu).

### Fixed
- **Release Workflow Reliability**: Replaced `tauri-action@v0` in `.github/workflows/release.yml` with explicit `npm run check`, `npx tauri build`, and `softprops/action-gh-release@v2`.

## [0.2.5] - 2026-12-03

> Terminal media paste & drag-drop upgrade, dependency updates, dynamic version badge, and Win32 clipboard/temp-file safety fixes.

### Added
- **Terminal Image Paste & Drag-Drop**: Added Win32 clipboard image detection (`app_clipboard_has_image`), PNG/bitmap temp extraction (`app_clipboard_save_image_temp`), and terminal file/image drag-and-drop routing (`app_save_dropped_image_temp`, `Ctrl+V` raw `\x16` image paste, `Alt+V` `\x1bv`, `Ctrl+Shift+Alt+V` fallback path paste).

### Fixed
- **Multi-Image Drop Collision**: Added an atomic sequence counter to `next_temp_paste_path` so concurrent image drops never overwrite each other within the same millisecond.
- **Win32 GDI Clipboard Guard**: Added `CreateCompatibleDC` validity check and cleanup in `app_clipboard_save_image_temp`.
- **Dynamic Dashboard Version Badge**: Updated `HeroGlassDashboard` to query `getVersion()` instead of displaying a hardcoded version string.

### Changed
- **Dependency Updates**: Updated frontend packages (`@tauri-apps/*`, `react`, `react-dom`, `lucide-react`, `zustand`, `tailwindcss`, `vite`) within SemVer ranges with 0 vulnerabilities.

## [0.2.4] - 2026-12-02

> Reliability & AI/Editor workflow polish: native clipboard reliability, updated 1-click update script, AI Agent & code editor fixes, and Wallpaper Engine resync refinements.

### Added
- **1-Click Update Script**: Added `update.bat` and `scripts/update-and-push.ps1` with toolchain detection and `WebView2Loader.dll` deployment.
- **Native Win32 Clipboard & Terminal Context Menu**: Added Win32 clipboard integration (`app_clipboard_read_text`, `app_clipboard_write_text`), physical keycode shortcut matching, and terminal context menu actions.

### Fixed
- **Release Metadata Sync**: Updated `app/package-lock.json` and `CHANGELOG.md` to `0.2.4`, updated `HeroGlassDashboard` version badge to `v0.2.4`, and fixed `scripts/update-and-push.ps1` Sameko-GCC path and MSVC detection.
- **AI Agent Panel**: Fixed offline assistant overwrite and missing fallback branches, preserved unlabelled fenced code blocks, surfaced remote API errors with safe local Ollama offline fallback, replaced `prompt()`/`alert()` with inline Save-to-File UI, used native clipboard copy, and auto-targeted or opened a terminal on **Run in Terminal**.
- **Preview & Code Editor**: Synced editor gutter scrolling, fixed `isDirty` handling on edit toggles and file switches, and sanitized external links in `MarkdownPreview`.
- **Terminal, UI & Backend Stability**: Guarded duplicate DOM paste events and `.panel-head` focus stealing in `TerminalPanel`, corrected `Ctrl+Tab` tooltip in `PanelHeader`, unified clipboard copy in `ExplorerPanel`, honored `--term-opacity` in unified-background glass mode, guarded async Tauri listeners in `BackgroundLayer`, bypassed stale cache on Wallpaper Engine rescan, added Win32 `GlobalFree` cleanup guards, made PTY shell detection case-insensitive, skipped unrunnable 0-byte `WindowsApps\pwsh.exe` aliases with automatic PowerShell/cmd ConPTY fallback and live shell title detection, and enabled GNU Tauri production builds in `scripts/update-and-push.ps1`.

## [0.2.3] - 2026-09-30

> Ergonomics upgrade: Hero Glass Dashboard, 5-tab Settings overhaul, Sameko-inspired curated color presets, smart dock anti-occlusion, and terminal font/cursor customization.

### Added
- **Hero Glass Dashboard**: Expansive frosted-glass empty workspace with live digital clock, date display, and 4 prominent quick-action cards (Terminal, Files, AI Agent, Web).
- **6 Curated Color Presets**: Sameko-inspired themes — Deep Ocean, Sakura Mist, Dracula Neon, Nordic Frost, Cyber Monokai, and Obsidian Minimal — fed into Material You HCT engine with Tinted Glass and Tinted Typography.
- **Terminal Font Size & Cursor Style**: Configurable font size (11–20px) and cursor style (block / underline / bar) with live hot-reload across all open terminals.
- **Smart Anti-Occlusion Dock (Typing Ghost Mode)**: Dock automatically fades to 12% opacity with `pointer-events: none` during active terminal typing, restoring smoothly 1.2s after typing stops or on bottom hot-zone hover.
- **Safe Bottom Inset**: Terminal viewport applies ergonomic bottom padding when dock is pinned so the prompt is never covered.
- **Tinted Glass & Typography CSS Variables**: `--ui-tinted-glass` (surface container with 65% alpha) and `--ui-tinted-text` (soft M3 onSurface avoiding harsh #fff).

### Changed
- **Settings Menu Overhaul**: Reorganized from 5 mixed tabs into 5 focused tabs — Display & Wallpaper, Colors & Presets, Terminal, Workspace, and Shortcuts & About.
- **Origami Chamfered Settings Rail**: Replaced rounded `r-full` navigation buttons with 45° chamfered rectangles (`.chamfer-tr`, 0px radius, metallic border, vertical primary accent indicator).
- **Color Source Expansion**: Added `preset` as a third color source alongside `brand` and `wallpaper`, with full HCT scheme resolution per preset.
- **All UI Labels Standardized to English**: Clean, professional English labels across all settings groups.

### Fixed
- **Preset Scheme Resolution**: `resolveScheme()` now correctly looks up preset seed and scheme when `colorSource === "preset"`, preventing fallback to wrong scheme.

## [0.2.2] - 2026-09-30

> Wallpaper Engine deep sync engine matching WESyncServer.js algorithm, HD/4K .tex texture carving, and translucent glassmorphism terminal layer.

### Added
- **True Wallpaper Engine Parser & Auto-Discovery**: Iterates through all Steam user profiles (`[profile].general.wallpaperconfig.selectedwallpapers`) in `config.json` across monitors, matching the exact discovery algorithm from the user's Spotify project (`WESyncServer.js`).
- **Embedded HD/4K Texture Extractor**: Binary parser automatically extracts 4K/HD raw PNG or JPEG images embedded inside `.tex` containers in Wallpaper Engine scene `.pkg` archives with zero polling overhead.
- **Translucent Glassmorphism Terminal**: Terminal canvas seamlessly renders over live Wallpaper Engine videos and scenes with configurable Dim Opacity (0–90%) and Blur Radius (0–20px) while maintaining 100% text contrast and readability for `agy`.
- **Persistent Background Settings**: Background preferences (mode, dim opacity, blur radius, sync colors) are automatically persisted across application launches.

### Fixed
- **Terminal Solid Black Occlusion**: Removed hardcoded opaque background override on `.term` when Unified Background is active, allowing live background video and scene textures to display beneath terminal sessions.
- **Root-level config.json parsing failure**: Fixed bug where `wallpaperconfig` was only queried at the root JSON level instead of nested under user profile branches.

> Hyprland / i3wm-inspired Industrial Minimalist UI refactoring, Origami BB chamfer cuts, 0px tiling panels, and Unified Background Provider with Wallpaper Engine sync.

### Added
- **Unified Background Provider**: Supports 3 distinct modes — Brand Solid Color, Custom Static Images (zero Base64 memory overhead via Tauri file asset URLs), and Zero-Polling Wallpaper Engine live video/scene wallpaper synchronization.
- **Dynamic HCT Palette Engine for Wallpaper Engine**: Auto-extracts dominant colors from active Steam wallpapers and harmonizes UI accents on the fly.
- **Origami BB Chamfer Utilities**: 45-degree chamfer cut utilities (`.chamfer-tr`, `.chamfer-all`) applied across Command Palette, Settings Modal, and micro-controls.

### Changed
- **Industrial Minimalist UI/UX Refactoring**: Completely eliminated rounded SaaS components and soft blurry shadows. All tiling workspace panels now feature sharp 0px corners, flush headers with zero wasted margins, 2px maximum radius on micro-buttons/tags, and 1px crisp high-contrast metallic borders.

## [0.2.0] - 2026-09-28

> Major upgrade: Rebrand to BinBox Studio, Dark Minimalist / Monochrome palette, brand new origami emblem logo, and high-performance async Terminal PTY I/O.

### Added
- **BinBox Studio Branding**: Modern typography and origami code emblem (`< >` origami geometric box) across desktop icons, titlebar, and system fetch.
- **Dark Minimalist / Monochrome Theme**: Deep dark backgrounds (`#0a0a0a` - `#121212`), metallic gray borders and accents, with high-contrast crisp white typography.

### Performance
- **Terminal PTY & IPC Optimization**: Batched xterm acknowledgements via compositor animation frames, non-blocking asynchronous session management preventing UI lockups and eliminating application "Not Responding" conditions under heavy command output.

## [0.1.5] - 2026-09-28

> Permanent Dock and Workspace titlebar visibility by default, restoring direct access to all Tethys panels and BinBox AI Assistant.

### Fixed
- **Permanent Dock and Titlebar Visibility**: Disabled `dockAutoHide` and `navAutoHide` by default (appearanceVersion 8), keeping the bottom dock and top workspace navigation permanently accessible with 1-click access to Terminal, Files, Web, System Monitor, and AI Agent.

## [0.1.4] - 2026-09-28

> Eliminate UI thread bottlenecks, deadlock risk on pipe writes, shell initialization delay, and unhandled 0-byte wallpaper fallback.

### Fixed
- **UI Thread & Non-blocking stdin writer**: Converted PTY stdin writes to a dedicated background OS thread communicating via `mpsc::channel`. `pty_write` returns immediately without blocking Tauri IPC or holding the `PtyManager.sessions` Mutex during pipe I/O.
- **Non-blocking Child Process Cleanup**: Moved `child.wait()` in `PtySession::drop` into an asynchronous background task so terminating sessions never blocks UI or Tauri command threads.
- **I/O Pipe Backpressure & Deadlock Elimination**: Increased `MAX_IN_FLIGHT` to 64 chunks, reduced `ACK_TIMEOUT` to 250ms, and bypassed backpressure for keystrokes/echo packets under 512 bytes so interactive typing never stalls.
- **Shell Startup Optimization**: Appended `-NoProfile` to PowerShell commands (`-NoLogo -NoProfile -NoExit -Command`) to prevent slow or hanging profile scripts from delaying terminal launch. Added `--norc --noprofile` for Bash, `--no-rcs` for Zsh, and `/Q` for CMD.
- **Solid-Color Desktop Graceful Fallback**: Protected `transcoded()` and `useTheme.ts` against 0-byte Windows `TranscodedWallpaper` files, falling back to brand palette without raising user-facing warning notices.

## [0.1.3] - 2026-09-28

> Fix window freezing, unresponsiveness, and terminal command input according to Tethys architectural pattern.

### Fixed
- Restored `apply_acrylic` with graceful `apply_mica` fallback in `lib.rs` (`app_window_set_vibrancy` and setup hook) matching Tethys model.
- Restored `body { background: transparent; }` in `App.css` to prevent composition conflicts between opaque DOM and transparent Tauri window.
- Restored default theme options (`colorSource: "wallpaper"`, `windowVibrancy: true`, `termOpacity: 0.6`) in `palette.ts` and automated migration in `App.tsx` (version 7).
- Restored `wallpaper.rs` path resolution matching Tethys standard.
- Synchronized `panelKeyRef` in `usePty.ts` ensuring command execution and keyboard input routing never stall.

## [0.1.2] - 2026-09-22

> Fix window collapse/white screen flash and corrupt 0-byte wallpaper handling.

### Fixed
- Restored `transparent: true` required by Tauri borderless windows to eliminate the white flash and window collapse on Windows.
- Completely removed `apply_acrylic` from startup setup hook to prevent DWM composition failure and mouse lag.
- Guarded `wallpaper_path` against 0-byte dummy `TranscodedWallpaper` files in Windows 11.

## [0.1.1] - 2026-09-22

> High-Performance & Zero-Lag Update for Windows 10/11.
> Resolves WebView2 transparency lag, DWM Acrylic stuttering, and startup wallpaper stalls.

### Fixed & Optimized — Performance & Smoothness
- **DirectComposition Hardware Acceleration**: Disabled `transparent: true` in `tauri.conf.json` to allow WebView2 native DirectComposition flip-model swapchains (60-144+ FPS without DWM software composition lag).
- **Windows 11 Native Mica Support**: Updated `app_window_set_vibrancy` to prioritize GPU-accelerated Mica over laggy undocumented Acrylic Gaussian blur behind the window.
- **Zero-Stall Instant Startup**: Changed default theme color source to BinBox Brand (`colorSource: "brand"`), eliminating startup main-thread freezing caused by decoding and quantizing 4K desktop wallpapers.
- **DWM Stability**: Disabled `windowVibrancy` by default on Windows to prevent mouse cursor input lag and frame drops during window moving, resizing, and terminal typing.
- **Crisp Terminal Visibility**: Enhanced default terminal background opacity to 0.85 for sharp text contrast.

## [0.1.0] - 2026-09-22

> Transformation to BinBox by Shadow.
> Added Built-in Code Editor and Interactive AI Agent Assistant.

### Added — BinBox Core Innovations
- Rebranded and personalized project as **BinBox** by **Shadow**.
- **Built-in Code Editor**: Edit files directly inside the workspace canvas with line numbers, syntax indentation, unsaved status tracking, and `Ctrl+S` file writing.
- **Interactive AI Agent Panel**: Integrated intelligent assistant supporting local Ollama or cloud LLMs, with 1-click terminal command execution (`binbox:run-command`) and direct file snippet saving (`fs_write_text`).
- Added `fs_write_text` backend command in Rust for secure file writing.
- Added AI Agent widget button to the floating Dock and Command Palette.

## [0.0.2-beta.1] - 2026-08-28

> Prerelease for Windows 10 and Windows 11. Native browser interaction and long-running
> WebView2 memory behavior still need extended manual soak testing.
> GitHub uses tag `v0.0.2-beta.1`; Windows installers carry version `0.0.2-1` because MSI
> requires a numeric-only prerelease identifier.

### Changed — interaction, material, and motion

- Panels change size instantly and only their position travels. Interpolating size was the
  one thing in the interface that re-ran layout on every frame, and every frame of it made
  the terminal reflow its whole scrollback and reallocate its WebGL texture.
- Shortened the layout and workspace transitions. A panel is the only thing moving on
  screen, so half a second only read as sluggish: a panel reaches its new place in 320ms,
  a workspace arrives in 380ms and leaves in 200ms.
- Rebuilt the empty-workspace card as a landscape one: the icon holds a column of its own
  and everything else reads as rows beside it, instead of a narrow centred stack that wrapped
  four times. It follows Material 3's type scale rather than compensating for small type with
  bold weight, the icon stands on its own instead of on a tonal disc, buttons are only as wide
  as their labels, and the keyboard hints are separated by space instead of a middle dot. The
  border is gone: a filled surface and an outline draw the same edge twice. A container query
  returns it to the stacked layout inside a narrow panel.
- The top bar follows Material You the way Settings already does. Workspace, window and
  add-workspace icons come from Material Symbols and the active workspace switches to the
  filled variant, so which tab is open reads from the icon's shape rather than from a tint.
  Targets are 32px, hover uses an 8% state layer instead of growing the button, and the type
  scale is M3 label-large.
- The active-workspace pill stretches as it travels. Its left edge settles in 400ms and its
  right edge in 500ms, which is Material's shape morph; two equal durations only slid a
  rectangle sideways.
- sysfetch stopped measuring things nobody reads. Every second it opened up to eight
  physical-drive handles and built the whole network-interface table to produce four numbers
  the panel has never printed; those are opt-in now. Static system facts are read once per
  run instead of on every mount, the panel stops polling entirely while the window is not
  focused, and a tick that would render identical numbers no longer re-renders at all.
- Switching workspaces is now a proper shared-axis slide: the outgoing workspace leaves in
  240ms on an accelerating curve while the incoming one arrives over 480ms on a decelerating
  one. Both used to take 440ms on the same curve, so for most of the switch two workspaces
  sat on screen at half opacity. Neither scales any more.
- Panel travel no longer overshoots. A 12% overshoot reads as a bounce on a 32px chip and
  as a wobble on a 700px terminal; large surfaces use M3 emphasized easing instead.
- Replaced every `backdrop-filter` with a wallpaper that is blurred once when it is read.
  The filter re-blurred a static image on every frame, and re-ran whenever the panel's own
  content changed, so each line of terminal output blurred the whole panel.
- Settings now uses Material Symbols with the `FILL` axis, so an option reads as on or off
  by its shape rather than by colour alone. Icons no longer sit on tinted plates, the type
  scale follows Material 3, and spacing within a group comes from one `gap`.
- Softened the squash-and-stretch on settings controls and removed it from text chips.
- The dock no longer lifts an icon's neighbours when one is hovered.
- Widened the selected panel's accent border so it reads at a normal sitting distance.
- Modal overlays use a Material 3 scrim instead of a full-screen blur.

### Fixed — interaction and layout

- Fullscreen left a strip of desktop uncovered along the taskbar edge. Windows pins an
  undecorated *maximized* window to the work area, and that flag survived the switch into
  fullscreen, so the window kept being pulled back off the taskbar.
- Panel buttons in the top row could not be clicked while the titlebar was set to auto-hide,
  which fullscreen turns on for you. The strip that keeps the bar revealed while it slides
  covered them.
- Settings' scroll bar was unstyled: the rule targeted `.set-content`, a class the component
  had stopped rendering.
- Long labels in the shortcut list were truncated mid-word instead of wrapping.

### Removed

- `Ctrl+Shift+Tab` for the next panel, replaced by `Ctrl+Tab`.

### Added — native browser

- Replaced the limited cross-origin iframe path with native WebView2 overlay surfaces for
  remote pages, while retaining the iframe and external-browser fallbacks.
- Added native back, forward, reload, stop, URL/title/loading state, in-page navigation,
  process-failure recovery, and slow-load recovery without recreating the browser window.
- Added shell-aware surface shaping: native pages follow panel moves and resizes, keep the
  panel's rounded lower corners, hide behind Settings and Command Palette, and cut out the
  floating dock and auto-hidden titlebar instead of covering them.
- Forwarded Tethys' allowlisted shortcuts from focused web content back to the shell, so
  workspace navigation, fullscreen, palette, settings, close, split, and reload remain usable.
- Added an LRU pool capped at four native surfaces. Extra browser panels park safely and can
  resume or open externally; covered surfaces request WebView2's low-memory target.
- Added lifecycle counters behind `TETHYS_BROWSER_STATS`, plus regression checks for URL
  normalization, history bounds, renderer limits, memory policy, overlay cleanup, and failure
  recovery.
- Added a compressed 25-second README demo and four interface stills covering launch,
  workspace switching, Settings, and wallpaper-derived theming.

### Performance

Measured in the repeatable Windows debug snapshot recorded during `0.0.2` development
(four idle terminals, app + WebView2 + console process tree, sampled after 10 seconds):

- Working set fell from `419.8 MB` to about `408 MB`: approximately **2.8% lower**.
- Private memory fell from `191.5 MB` to about `187 MB`: approximately **2.3% lower**.

Deterministic workload reductions visible in the implementation:

- Removed **100% of per-frame panel-size interpolation**. Layout travel dropped from 520ms
  to 320ms (**38.5% shorter**), while terminal dimensions now change once instead of forcing
  scrollback reflow and WebGL texture reallocation on every animation frame.
- Shortened the outgoing workspace transition from 440ms to 240ms (**45.5% shorter**), so
  the old and new workspaces spend substantially less time composited together.
- Removed the default sysfetch drive/network polling path: up to eight physical-drive handle
  opens per second and the unused network-interface table are now **100% eliminated** unless
  that data is explicitly requested.
- Removed live `backdrop-filter` work from the large, frequently redrawn surfaces and blur the
  wallpaper once when it is loaded. This eliminates the repeated full-panel blur pass from
  every terminal-output repaint.
- Hidden auxiliary panels are unmounted after workspace transitions, releasing their iframe,
  decoded image, preview DOM, watcher, and audio resources. Terminals remain mounted so PTY
  sessions stay alive.
- Native browser renderers are capped at four. Compared with an unbounded design, eight open
  browser panels therefore use at most four native surfaces (**50% fewer native surfaces**),
  with parked panels retaining their URL and fallback UI.

Estimated beta impact (engineering estimate, not a native benchmark):

- The one-time wallpaper blur is expected to reduce compositor/GPU work by roughly **15–35%**
  during sustained terminal output in glass mode, depending on GPU, resolution, and wallpaper.
- WebView2's low-memory target is expected to reduce the working set of a temporarily covered
  native page by roughly **10–30%**; actual savings depend heavily on the page and runtime.
  The four-surface cap is enforced, but native browser RAM still needs the manual benchmark
  matrix recorded in `plans/native-browser/CHECKLIST.md`.

### Added — platform and lifecycle

- Added native drive discovery, drive switching, back/forward history, and mouse navigation buttons to Explorer.
- Added lazy image thumbnails and file-type icons to Explorer.
- Replaced the tiled Settings panel with a lazy-loaded modal and added dock, navigation, window, and terminal controls.
- Added native window edge resizing, maximize-state tracking, fullscreen handling, and the Windows system menu on titlebar right-click.
- Added a configurable terminal scrollback limit from 1,000 to 20,000 lines.

### Changed — platform and lifecycle

- Hidden auxiliary panels are now unmounted after workspace transitions, releasing iframe, decoded image, preview DOM, watcher, and audio resources. Terminal panels remain mounted so PTY and agent sessions continue running.
- WebView2 now receives the native low-memory target when Tethys loses focus and returns to the normal target when focus comes back, without suspending terminal processing.
- Reduced the default xterm scrollback limit from 10,000 to 5,000 lines; changes apply to running terminals immediately.
- Fullscreen mode now auto-hides the titlebar and dock while keeping both reachable by pointer.
- Simplified the README around Tethys' current capabilities and removed competitor comparisons.

### Fixed — platform and lifecycle

- Made terminal selections clearly visible in both active and inactive panels.
- Reloading with F5 now refreshes only the focused embedded web panel instead of restarting Tethys.
- Fixed the dock auto-hide edge trigger so hovering at the bottom reliably reveals the dock.
- Routed F11 through the native app window so fullscreen covers the complete monitor rather than being consumed by embedded content.
- Explicitly disabled WebView2 DevTools and its F12 shortcut in release builds.
- Prevented double-clicks on workspace tabs from accidentally maximizing the window.
- Restored colored `ls` and `dir` output when Tethys falls back to Windows PowerShell 5.1.
- Fixed unsupported README glyphs and malformed markup.

## [0.0.1] - 2026-08-24

> First public beta for Windows 10 and Windows 11.

### Added

- Shipped the initial Tauri 2 desktop application with a native Windows ConPTY backend and xterm.js WebGL rendering.
- Added split, resize, drag-and-drop tiling; multiple persistent workspaces; keyboard navigation; and animated workspace switching.
- Added Markdown, image, SVG, text, and Git diff previews with live file watching.
- Added Explorer, embedded web, system information, media, and settings panels.
- Added wallpaper-derived Material You themes, Acrylic/Mica window effects, ANSI color generation, and persistent UI state.
- Added OSC 133 command blocks, command status, output copying, and block navigation for PowerShell.
- Added signed GitHub release automation and in-app updater support.

### Performance

- Added bounded PTY backpressure and batched binary channel output to keep terminal throughput from growing memory without limit.
- Released WebGL resources for hidden terminals and restored them when their workspace becomes visible.
- Lazy-loaded terminal image support and stopped inactive file watchers, media polling, and audio work.
- Ensured child shells are terminated when their panel or the app closes.

[Unreleased]: https://github.com/QuangquyNguyenvo/Tethys/compare/v0.0.2-beta.1...HEAD
[0.0.2-beta.1]: https://github.com/QuangquyNguyenvo/Tethys/compare/v0.0.1...v0.0.2-beta.1
[0.0.1]: https://github.com/QuangquyNguyenvo/Tethys/releases/tag/v0.0.1
