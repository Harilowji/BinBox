import { create } from "zustand";
import { getVersion } from "@tauri-apps/api/app";
import { invoke } from "@tauri-apps/api/core";
import { check as checkForUpdate, type Update } from "@tauri-apps/plugin-updater";
import { relaunch } from "@tauri-apps/plugin-process";

export type UpdateState = "idle" | "checking" | "none" | "available" | "downloading" | "installed" | "error";

type GithubAsset = {
  name?: string;
  browser_download_url?: string;
};

type GithubRelease = {
  tag_name?: string;
  assets?: GithubAsset[];
};

const GITHUB_LATEST_RELEASE_API = "https://api.github.com/repos/Harilowji/BinBox/releases/latest";

function normalizeVersion(raw: string): number[] {
  const clean = raw.trim().replace(/^v/i, "").split("-")[0];
  return clean.split(".").map((n) => parseInt(n, 10) || 0);
}

function compareSemver(a: string, b: string): number {
  const pa = normalizeVersion(a);
  const pb = normalizeVersion(b);
  const len = Math.max(pa.length, pb.length);
  for (let i = 0; i < len; i++) {
    const da = pa[i] ?? 0;
    const db = pb[i] ?? 0;
    if (da > db) return 1;
    if (da < db) return -1;
  }
  return 0;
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
    if (cur === "checking" || cur === "downloading") return;
    if (!silent) {
      set({ state: "checking", error: "" });
    }

    let currentVer = get().currentVersion;
    if (!currentVer) {
      try {
        currentVer = await getVersion();
        set({ currentVersion: currentVer });
      } catch {
        currentVer = "0.0.0";
      }
    }

    // 1. Thử Tauri Updater chính thức (nếu release có latest.json + chữ ký).
    try {
      const result = await checkForUpdate();
      if (result) {
        set({
          state: "available",
          latestVersion: result.version,
          tauriUpdate: result,
          downloadUrl: "",
          assetName: "",
          error: "",
        });
        return;
      }
    } catch {
      // Bỏ qua nếu release chưa tạo latest.json và fallback sang GitHub Releases API.
    }

    // 2. Fallback sang GitHub Releases API (tải trực tiếp *-setup.exe hoặc *.msi).
    try {
      const res = await fetch(GITHUB_LATEST_RELEASE_API, {
        headers: { Accept: "application/vnd.github+json" },
      });
      if (!res.ok) {
        throw new Error(`GitHub API HTTP ${res.status}`);
      }
      const data = (await res.json()) as GithubRelease;
      const tag = (data.tag_name ?? "").replace(/^v/i, "");
      if (tag && compareSemver(tag, currentVer) > 0) {
        const assets = data.assets ?? [];
        const exeAsset = assets.find((a) => a.name?.toLowerCase().endsWith("-setup.exe"));
        const msiAsset = assets.find((a) => a.name?.toLowerCase().endsWith(".msi"));
        const picked = exeAsset ?? msiAsset;
        if (picked?.browser_download_url && picked.name) {
          set({
            state: "available",
            latestVersion: tag,
            downloadUrl: picked.browser_download_url,
            assetName: picked.name,
            tauriUpdate: null,
            error: "",
          });
          return;
        }
      }
      if (!silent) {
        set({ state: "none", error: "" });
      }
    } catch (err) {
      if (!silent) {
        set({ state: "error", error: String(err) });
      }
    }
  },

  restartToUpdate: async () => {
    const { state, tauriUpdate, downloadUrl, assetName } = get();
    if (state === "downloading") return;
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
