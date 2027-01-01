/**
 * Ảnh chụp hình học của canvas ở lần render gần nhất.
 *
 * `Tiles` là chỗ duy nhất biết panel nào đang nằm ở toạ độ nào, nhưng store mới là chỗ
 * xử lý kéo thả. Cho store `import Tiles` sẽ thành vòng lặp import. Một ô nhớ nhỏ ở giữa
 * rẻ hơn nhiều so với đẩy toàn bộ logic kéo thả vào tầng React.
 */
import type { Layout, Rect } from "./geometry";
import { clampRatio, leaf, type Node } from "./tree";
import type { Panel, Workspace } from "../store/sessions";

export type Snapshot = {
  layout: Layout;
  /** Khung canvas trong toạ độ viewport — dùng để đổi clientX/Y sang toạ độ canvas. */
  origin: Rect;
};

let snapshot: Snapshot | null = null;

export const setSnapshot = (s: Snapshot | null) => {
  snapshot = s;
};

export const getSnapshot = () => snapshot;

const record = (value: unknown): value is Record<string, unknown> =>
  !!value && typeof value === "object" && !Array.isArray(value);

// Keys are also interpolated into DOM selectors and identify mounted PTYs across workspaces.
const validKey = (value: unknown): value is string =>
  typeof value === "string" && /^[\w.:-]{1,128}$/.test(value);

function readPanel(value: unknown): Panel | null {
  if (!record(value) || !validKey(value.key)) return null;
  const { key, shell, cwd, path, mode, url } = value;
  const type = value.type ?? (path ? "preview" : "terminal");
  if (type !== "terminal" && type !== "preview" && type !== "explorer" &&
      type !== "web" && type !== "system" && type !== "ai") return null;
  const panel: Panel = { key, type };
  if (typeof shell === "string") panel.shell = shell;
  if (typeof cwd === "string") panel.cwd = cwd;
  if (typeof path === "string" && path.trim()) panel.path = path;
  if (type === "preview" && !panel.path) return null;
  if (typeof url === "string") panel.url = url;
  if (mode === "auto" || mode === "image" || mode === "markdown" || mode === "diff" || mode === "text") {
    panel.mode = mode;
  }
  return panel;
}

/** Storage supplies untyped JSON. Salvage valid branches, then reattach orphaned panels once. */
export function restoreWorkspaces(saved: unknown, legacy: Workspace): Workspace[] {
  const workspaces: Workspace[] = [];
  const ids = new Set<string>();
  const keys = new Set<string>();
  function readWorkspace(value: unknown) {
    if (!record(value) || !validKey(value.id) || ids.has(value.id) || !Array.isArray(value.panels)) return;
    const panels: Panel[] = [];
    const unused = new Set<string>();
    for (const item of value.panels) {
      const panel = readPanel(item);
      if (!panel || keys.has(panel.key)) continue;
      keys.add(panel.key);
      unused.add(panel.key);
      panels.push(panel);
    }
    const seen = new WeakSet();
    function readTree(n: unknown, depth = 0): Node | null {
      if (!record(n) || depth > 128 || seen.has(n)) return null;
      seen.add(n);
      if (n.kind === "leaf") return validKey(n.key) && unused.delete(n.key) ? leaf(n.key) : null;
      if (n.kind !== "split") return null;
      const a = readTree(n.a, depth + 1);
      const b = readTree(n.b, depth + 1);
      if (!a || !b) return a ?? b;
      const ratio = typeof n.ratio === "number" ? clampRatio(n.ratio) : 0.5;
      return { kind: "split", dir: n.dir === "col" ? "col" : "row", ratio, a, b };
    }
    let tree = readTree(value.tree);
    // Pair adjacent nodes so a broken or missing tree cannot produce a deep linear chain.
    let level = Array.from(unused, leaf);
    if (tree) level.unshift(tree);
    while (level.length > 1) {
      const next: Node[] = [];
      for (let i = 0; i < level.length; i += 2) {
        const a = level[i], b = level[i + 1];
        next.push(b ? { kind: "split", dir: "row", ratio: 0.5, a, b } : a);
      }
      level = next;
    }
    tree = level[0] ?? null;
    const focused = panels.find((p) => p.key === value.focused)?.key ?? panels[0]?.key ?? null;
    const name = typeof value.name === "string" && value.name.trim() ? value.name : `Workspace ${workspaces.length + 1}`;
    ids.add(value.id);
    workspaces.push({ id: value.id, name, tree, panels, focused });
  }
  if (Array.isArray(saved)) saved.forEach(readWorkspace);
  if (!workspaces.length) readWorkspace(legacy);
  return workspaces;
}
