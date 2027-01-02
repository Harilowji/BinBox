import { create } from "zustand";
import { getVersion } from "@tauri-apps/api/app";
import { invoke } from "@tauri-apps/api/core";
import { check as checkForUpdate, type Update } from "@tauri-apps/plugin-updater";
import { relaunch } from "@tauri-apps/plugin-process";

export type UpdateState = "idle" | "checking" | "none" | "available" | "downloading" | "installed" | "error";

export type GithubAsset = {
  name?: string;
  browser_download_url?: string;
};

type GithubRelease = {
  tag_name?: string;
  draft?: boolean;
  assets?: GithubAsset[];
};

export type SelectedInstallerAsset = {
  name: string;
  downloadUrl: string;
};

const GITHUB_LATEST_RELEASE_API = "https://api.github.com/repos/Harilowji/BinBox/releases/latest";
const OFFICIAL_RELEASE_URL_PREFIX = "/harilowji/binbox/releases/download/";
const TAURI_UPDATER_TIMEOUT_MS = 6_000;
const UPDATE_CHECK_TIMEOUT_MS = 15_000;
const SEMVER_RE = /^v?\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?$/i;

export function isValidSemver(raw: string): boolean {
  return SEMVER_RE.test(raw.trim());
}

/**
 * Normalizes BinBox's Windows MSI numeric prerelease (`X.Y.Z-N`) to the equivalent
 * GitHub beta tag (`X.Y.Z-beta.N`) so prerelease builds do not falsely treat their own
 * GitHub tag as newer.
 */
export function normalizeReleaseVersion(raw: string): string {
  const cleaned = raw.trim().replace(/^v/i, "").split("+")[0];
  return cleaned.replace(/^(\d+\.\d+\.\d+)-(\d+)$/, "$1-beta.$2");
}

function parseSemver(raw: string): { core: number[]; pre: string[] } {
  const cleaned = raw.trim().replace(/^v/i, "").split("+")[0];
  const dash = cleaned.indexOf("-");
  const coreStr = dash === -1 ? cleaned : cleaned.slice(0, dash);
  const preStr = dash === -1 ? "" : cleaned.slice(dash + 1);
  const core = coreStr.split(".").map((n) => parseInt(n, 10) || 0);
  const pre = preStr ? preStr.split(".").filter(Boolean) : [];
  return { core, pre };
}

export function compareSemver(a: string, b: string): number {
  const pa = parseSemver(a);
  const pb = parseSemver(b);
  const len = Math.max(pa.core.length, pb.core.length);
  for (let i = 0; i < len; i++) {
    const da = pa.core[i] ?? 0;
    const db = pb.core[i] ?? 0;
    if (da > db) return 1;
    if (da < db) return -1;
  }
  if (pa.pre.length === 0 && pb.pre.length === 0) return 0;
  // Per SemVer 2.0.0: a release without prerelease has higher precedence than a prerelease.
  if (pa.pre.length === 0) return 1;
  if (pb.pre.length === 0) return -1;
  const preLen = Math.max(pa.pre.length, pb.pre.length);
  for (let i = 0; i < preLen; i++) {
    const sa = pa.pre[i];
    const sb = pb.pre[i];
    if (sa === undefined) return -1;
    if (sb === undefined) return 1;
    if (sa === sb) continue;
    const numA = /^\d+$/.test(sa);
    const numB = /^\d+$/.test(sb);
    if (numA && numB) return Number(sa) > Number(sb) ? 1 : -1;
    if (numA !== numB) return numA ? -1 : 1;
    return sa > sb ? 1 : -1;
  }
  return 0;
}

export function isNewerVersion(latestTag: string, currentVersion: string): boolean {
  if (!isValidSemver(latestTag) || !isValidSemver(currentVersion)) {
    return false;
  }
  const normalizedCurrent = normalizeReleaseVersion(currentVersion);
  if (normalizedCurrent === "0.0.0") {
    return false;
  }
  const normalizedLatest = normalizeReleaseVersion(latestTag);
  return compareSemver(normalizedLatest, normalizedCurrent) > 0;
}

function isTrustedReleaseDownloadUrl(rawUrl: string): boolean {
  try {
    const parsed = new URL(rawUrl.trim());
    if (parsed.protocol !== "https:" || parsed.username || parsed.password || parsed.port) {
      return false;
    }
    if (parsed.hostname.toLowerCase() !== "github.com") {
      return false;
    }
    const lowerPath = parsed.pathname.toLowerCase();
    if (
      !lowerPath.startsWith(OFFICIAL_RELEASE_URL_PREFIX) ||
      lowerPath.length <= OFFICIAL_RELEASE_URL_PREFIX.length
    ) {
      return false;
    }
    const segs = parsed.pathname.split("/").filter(Boolean);
    return !segs.some((s) => s === "." || s === "..");
  } catch {
    return false;
  }
}

function isSafeAssetName(name: string): boolean {
  return (
    name.length > 0 &&
    name.length <= 128 &&
    !name.includes("..") &&
    /^[A-Za-z0-9._-]+$/.test(name)
  );
}

/**
 * Selects the best Windows installer asset from a GitHub Release, preferring x64 NSIS
 * (`*-setup.exe`) over ARM64 and MSI packages, while rejecting untrusted URLs and non-installers.
 */
export function selectWindowsInstallerAsset(
  assets: GithubAsset[],
): SelectedInstallerAsset | null {
  let best: SelectedInstallerAsset | null = null;
  let bestScore = -1;

  for (const asset of assets) {
    const name = asset.name?.trim() ?? "";
    const url = asset.browser_download_url?.trim() ?? "";
    if (!name || !url || !isSafeAssetName(name) || !isTrustedReleaseDownloadUrl(url)) {
      continue;
    }
    const lower = name.toLowerCase();
    const isSetupExe = lower.endsWith("-setup.exe");
    const isMsi = lower.endsWith(".msi");
    if (!isSetupExe && !isMsi) {
      continue;
    }

    const isX64 = /(?:^|[._-])(x64|x86_64|amd64)(?:[._-]|$)/.test(lower);
    const isArm64 = /(?:^|[._-])(arm64|aarch64)(?:[._-]|$)/.test(lower);

    let score = 0;
    if (isSetupExe) {
      score = isX64 ? 60 : !isArm64 ? 50 : 40;
    } else if (isMsi) {
      score = isX64 ? 30 : !isArm64 ? 20 : 10;
    }

    if (score > bestScore) {
      bestScore = score;
      best = { name, downloadUrl: url };
    }
  }

  return best;
}

type AppUpdaterStore = {
  state: UpdateState;
  currentVersion: string;
  latestVersion: string;
  downloadUrl: string;
  assetName: string;
  tauriUpdate: Update | null;
  error: string;
  checkForUpdates: (silent?: boolean) => Promise<void>;
  restartToUpdate: () => Promise<void>;
};

let autoCheckStarted = false;

export const useAppUpdater = create<AppUpdaterStore>((set, get) => ({
  state: "idle",
  currentVersion: "",
  latestVersion: "",
  downloadUrl: "",
  assetName: "",
  tauriUpdate: null,
  error: "",

  checkForUpdates: async (silent = false) => {
    const cur = get().state;
    if (cur === "checking" || cur === "downloading" || cur === "installed") return;
    if (!silent) {
      set({ state: "checking", error: "" });
    }

    let currentVer = get().currentVersion;
    if (!currentVer) {
      try {
        currentVer = (await getVersion()).trim();
        if (currentVer) {
          set({ currentVersion: currentVer });
        }
      } catch {
        currentVer = "";
      }
    }
    if (!currentVer || !isValidSemver(currentVer)) {
      if (!silent) {
        set({ state: "error", error: "Could not read current app version" });
      }
      return;
    }

    // 1. Thử Tauri Updater chính thức (nếu release có latest.json + chữ ký), có giới hạn thời gian.
    let tauriTimer: number | null = null;
    try {
      const result = await Promise.race<Update | null>([
        checkForUpdate(),
        new Promise<null>((resolve) => {
          tauriTimer = window.setTimeout(() => resolve(null), TAURI_UPDATER_TIMEOUT_MS);
        }),
      ]);
      if (result && isNewerVersion(result.version, currentVer)) {
        set({
          state: "available",
          latestVersion: result.version.replace(/^v/i, ""),
          tauriUpdate: result,
          downloadUrl: "",
          assetName: "",
          error: "",
        });
        return;
      }
    } catch {
      // Bỏ qua nếu release chưa tạo latest.json và fallback sang GitHub Releases API.
    } finally {
      if (tauriTimer !== null) {
        window.clearTimeout(tauriTimer);
      }
    }

    // 2. Fallback sang GitHub Releases API (tải trực tiếp *-setup.exe hoặc *.msi).
    const controller = new AbortController();
    const timer = window.setTimeout(() => controller.abort(), UPDATE_CHECK_TIMEOUT_MS);
    try {
      const res = await fetch(GITHUB_LATEST_RELEASE_API, {
        headers: { Accept: "application/vnd.github+json" },
        cache: "no-store",
        signal: controller.signal,
      });
      if (!res.ok) {
        throw new Error(`GitHub API HTTP ${res.status}`);
      }
      const data = (await res.json()) as GithubRelease;
      const rawTag = (data.tag_name ?? "").trim();
      const tag = rawTag.replace(/^v/i, "");
      if (!data.draft && tag && isNewerVersion(rawTag, currentVer)) {
        const picked = selectWindowsInstallerAsset(data.assets ?? []);
        if (picked) {
          set({
            state: "available",
            latestVersion: tag,
            downloadUrl: picked.downloadUrl,
            assetName: picked.name,
            tauriUpdate: null,
            error: "",
          });
          return;
        }
        if (!silent) {
          set({
            state: "error",
            latestVersion: tag,
            downloadUrl: "",
            assetName: "",
            tauriUpdate: null,
            error: `Release v${tag} has no Windows installer asset yet`,
          });
        }
        return;
      }
      if (!silent) {
        set({
          state: "none",
          latestVersion: "",
          downloadUrl: "",
          assetName: "",
          tauriUpdate: null,
          error: "",
        });
      } else if (get().state === "available") {
        set({
          state: "idle",
          latestVersion: "",
          downloadUrl: "",
          assetName: "",
          tauriUpdate: null,
          error: "",
        });
      }
    } catch (err) {
      if (!silent) {
        const msg =
          err instanceof DOMException && err.name === "AbortError"
            ? "Update check timed out"
            : String(err);
        set({ state: "error", error: msg });
      }
    } finally {
      window.clearTimeout(timer);
    }
  },

  restartToUpdate: async () => {
    const { state, tauriUpdate, downloadUrl, assetName } = get();
    if (state === "downloading" || state === "installed") return;
    if (!tauriUpdate && (!downloadUrl || !assetName)) return;

    set({ state: "downloading", error: "" });
    try {
      if (tauriUpdate) {
        await tauriUpdate.downloadAndInstall();
        set({ state: "installed" });
        await relaunch();
        return;
      }
      await invoke("app_download_and_install_update", {
        downloadUrl,
        assetName,
      });
      set({ state: "installed" });
    } catch (err) {
      set({ state: "error", error: String(err) });
    }
  },
}));

/** Tự động kiểm tra bản mới 1 lần sau khi mở app (không làm phiền nếu đang ở bản mới nhất). */
export function scheduleInitialUpdateCheck(): void {
  if (autoCheckStarted || typeof window === "undefined") return;
  if (!("__TAURI_INTERNALS__" in window)) return;
  autoCheckStarted = true;
  window.setTimeout(() => {
    useAppUpdater.getState().checkForUpdates(true).catch(() => {});
  }, 3500);
}
