export type Draft = {
  path: string;
  original: string;
  text: string;
  pending?: Promise<void>;
};

// Hidden workspaces unmount auxiliary panels. Retain only unsaved buffers, never DOM nodes.
const drafts = new Map<string, Draft>();

export function getDraft(id: string, path: string) {
  const draft = drafts.get(id);
  return draft?.path === path ? draft : undefined;
}

export function setDirty(id: string, draft: Draft | null) {
  if (draft) drafts.set(id, draft);
  else drafts.delete(id);
}

export function confirmDiscard(ids?: string[]): boolean {
  const dirty = ids ? ids.filter((id) => drafts.has(id)) : [...drafts.keys()];
  if (!dirty.length) return true;
  const paths = dirty.map((id) => drafts.get(id)!.path);
  if (!window.confirm(`Discard unsaved changes?\n\n${paths.join("\n")}`)) return false;
  for (const id of dirty) drafts.delete(id);
  return true;
}

export function editorText(raw: string): string {
  return raw.replace(/^\uFEFF/, "").replace(/\r\n?/g, "\n");
}

export function diskText(original: string, text: string): string {
  const bom = original.startsWith("\uFEFF") ? "\uFEFF" : "";
  const eol = original.match(/\r\n?|\n/)?.[0] ?? "\n";
  return bom + (eol === "\n" ? text : text.replace(/\n/g, eol));
}
