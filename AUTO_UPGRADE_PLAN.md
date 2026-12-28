# BinBox Studio — Auto Upgrade Plan (`agy-auto-upgrade`)

Date: 2026-12-28
Branch: `agy-auto-upgrade`

## Audit Summary
`BinBox` is a Windows-first Tauri v2 + React 19 + xterm.js + Rust ConPTY tiling workspace (`app/`). Existing CI checks (`npm run check` — 9 verification scripts) and Vite TypeScript build (`npm run build`) pass cleanly on baseline. The Rust backend already received security/stability hardening on `main`, while a deep audit of the React frontend and UX flows uncovered several high-impact runtime safety, security/confirmation, and UX gaps.

## Priority Plan

### P0 — Runtime Crash & Destructive Action Guards
1. **Prevent White-Screen Crash on Panel Errors & Non-Tauri Terminal Launch**:
   - `Tiles.tsx` mounts lazy panels (`TerminalPanel`, `ExplorerPanel`, `PreviewPanel`, `AiPanel`, `WebPanel`, `SystemPanel`) without an ErrorBoundary; any unexpected runtime exception unmounts the entire app and kills all active PTY sessions.
   - `usePty.ts` invokes `new Channel<ArrayBuffer>()` synchronously, which throws when the Tauri IPC bridge (`__TAURI_INTERNALS__`) is unavailable (e.g., Vite preview/browser UI QA), crashing React on any Terminal click or `Ctrl+T`.
   - **Fix**: Add `PanelErrorBoundary` (`app/src/ui/PanelErrorBoundary.tsx`) wrapping each tile in `Tiles.tsx` with Retry/Close recovery, and guard `usePty.ts` when `__TAURI_INTERNALS__` is absent to show a clean inline terminal notice without crashing.
2. **2-Step Confirmation Guard for `1-Click Update & Push to GitHub` (`SettingsModal.tsx`)**:
   - Clicking `Cập nhật ngay` triggers `invoke("app_launch_dev_update")` immediately with no confirmation and logs errors only to `console.error`.
   - **Fix**: Require a two-step inline confirmation (`Confirm Push?`, auto-resets after 5s) plus accessible inline status/error feedback and safe handling outside desktop mode.

### P1 — AI Assistant Reliability, Formatting & Preview Hygiene
3. **Structured Markdown Rendering + Request Cancel + API Key Toggle (`AiPanel.tsx`)**:
   - AI replies (including the built-in welcome message) render raw `**bold**`, `` `inline code` ``, and bullet/numbered markers literally inside `<p>` tags.
   - `abortControllerRef` exists for unmount cleanup, yet users cannot cancel an in-flight AI request from the UI (`Send` button is simply disabled).
   - API Key field lacks a Show/Hide toggle, and `copyToClipboard` displays `"Copied"` even when clipboard writes reject.
   - **Fix**: Add safe, zero-`innerHTML` Markdown parser (`app/src/ai/aiMarkdown.ts`) supporting bold, italic, inline code, bullet lists, and numbered lists; add an active Stop/Cancel button during `loading`; add an accessible Show/Hide API Key eye toggle; only mark `"Copied"` after clipboard write resolves.
4. **Browser Preview / Offline Console Hygiene (`useAppUpdater.ts`, `ExplorerPanel.tsx`, `SettingsModal.tsx`)**:
   - Skip automatic background GitHub API polling in `scheduleInitialUpdateCheck()` outside Tauri to avoid unauthenticated rate-limit/network console noise.
   - Show a clean human-readable message in `ExplorerPanel` and fallback version display in `SettingsModal` when Tauri IPC is unavailable.

### P2 — High-Impact Upgrades & Automated Verification
5. **Smart Tokenized Command Palette Search (`app/src/palette/filterCommands.ts`, `CommandPalette.tsx`)**:
   - Upgrade substring search to diacritic-insensitive multi-token search with relevance ranking (so queries like `"new term"` or `"layout spiral"` match accurately), live match counter (`X / Y`), clear button, and `Home`/`End` keyboard navigation.
6. **Automated Unit & Guard Tests (`app/scripts/check-palette-ai.mjs`)**:
   - Wire into `npm run check` to unit-test `filterCommands`, `aiMarkdown` block/inline parsing, and static safety guards for `PanelErrorBoundary`, `usePty`, `SettingsModal`, and `AiPanel`.

## Verification Plan
- Run `npm run check` (all 10 scripts, 0 failures) and `npm run build` (`tsc && vite build`, 0 errors).
- Launch Vite preview on `127.0.0.1` with an isolated Chrome profile under `D:\Temp\agy-sweep\`, drive real-screen `/computer-use` interactions across Settings (including 2-step push confirmation + tab switching + theme toggle), Command Palette (`Ctrl+K`, tokenized search, executing `Open AI Agent Assistant`), AI Panel (formatted Markdown welcome, quick-action offline reply, Stop/Cancel & Config API key Show/Hide toggle), Terminal panel safe guard (Dock click without white-screen crash), Workspace switching, mobile/narrow resize, and DevTools Console verification (`0` errors).
