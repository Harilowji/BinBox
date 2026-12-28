import type { CommandItem } from "./commands";

export function normalizeSearchText(value: string): string {
  return value
    .normalize("NFD")
    .replace(/[\u0300-\u036f]/g, "")
    .replace(/đ/g, "d")
    .replace(/Đ/g, "d")
    .toLowerCase()
    .trim();
}

/**
 * Multi-token, diacritic-insensitive command search with relevance ranking.
 * Every whitespace-separated query token must match across title, category, or shortcut.
 */
export function filterCommands(commands: CommandItem[], query: string): CommandItem[] {
  const normalizedQuery = normalizeSearchText(query);
  if (!normalizedQuery) return commands;

  const tokens = normalizedQuery.split(/\s+/).filter(Boolean);
  if (tokens.length === 0) return commands;

  const scored: { item: CommandItem; score: number; index: number }[] = [];

  for (let index = 0; index < commands.length; index += 1) {
    const item = commands[index];
    const title = normalizeSearchText(item.title);
    const category = normalizeSearchText(item.category);
    const shortcut = normalizeSearchText(item.shortcut ?? "");
    const combined = `${title} ${category} ${shortcut}`;

    if (!tokens.every((token) => combined.includes(token))) {
      continue;
    }

    let score = 0;
    if (title === normalizedQuery) score += 120;
    else if (title.startsWith(normalizedQuery)) score += 90;
    else if (title.includes(normalizedQuery)) score += 60;

    for (const token of tokens) {
      if (title.startsWith(token)) score += 25;
      else if (title.includes(` ${token}`)) score += 20;
      else if (title.includes(token)) score += 12;
      else if (category.includes(token)) score += 6;
      else if (shortcut.includes(token)) score += 4;
    }

    scored.push({ item, score, index });
  }

  scored.sort((a, b) => b.score - a.score || a.index - b.index);
  return scored.map((entry) => entry.item);
}
