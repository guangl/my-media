import { z } from "zod";
import type { ContentUnit } from "../../gen/mymedia/v1/system_pb";

const appearance = z.object({
  size: z.number().int().min(14).max(32),
  spacing: z.enum(["compact", "normal", "loose"]),
  theme: z.enum(["auto", "paper", "night"]),
});
export type Appearance = z.infer<typeof appearance>;
export const defaults: Appearance = { size: 20, spacing: "normal", theme: "auto" };
const settingsKey = "mymedia:novel:appearance";

const position = z.object({
  revision: z.string(),
  chapter: z.number().int().nonnegative(),
  part: z.number().int().nonnegative(),
  fraction: z.number().min(0).max(1),
});
type Position = z.infer<typeof position>;

function stored(key: string) {
  try {
    return JSON.parse(localStorage.getItem(key) ?? "null") as unknown;
  } catch {
    return null;
  }
}

function save(key: string, value: Appearance | Position) {
  try {
    localStorage.setItem(key, JSON.stringify(value));
  } catch {
    // Reading still works in private tabs with storage disabled.
  }
}

export function loadAppearance(): Appearance {
  return appearance.safeParse(stored(settingsKey)).data ?? defaults;
}

export function saveAppearance(value: Appearance) {
  save(settingsKey, value);
}

export function resume(id: string, revision: string, chapter: number, parts: number) {
  const saved = position.safeParse(stored("mymedia:novel:position:" + id)).data;
  if (saved && saved.revision === revision && saved.chapter === chapter && saved.part < parts) {
    return { part: saved.part, fraction: saved.fraction };
  }
  return { part: 0, fraction: 0 };
}

export function savePosition(id: string, value: Position) {
  save("mymedia:novel:position:" + id, value);
}

export function chapterPosition(fraction: number, count: number) {
  const raw = fraction * count;
  const nearest = Math.round(raw);
  const offset = Math.abs(nearest - raw) < 1e-9 ? nearest : raw;
  const part = Math.min(count - 1, Math.floor(offset));
  return { part, fraction: offset - part };
}

export function searchChapters(units: Pick<ContentUnit, "group" | "title">[], query: string) {
  if (!query.trim()) return units.map((_, i) => i);
  const terms = query.normalize("NFKC").toLowerCase().trim().split(/\s+/);
  return units.flatMap(({ title, group }, i) => {
    const text = (group + " " + title).normalize("NFKC").toLowerCase();
    return terms.every((term) => text.includes(term) || term === String(i + 1)) ? [i] : [];
  });
}

// A TXT without chapter headings can be an entire novel. Bound each layout
// pass while retaining all text, including line endings and surrogate pairs.
export function splitChapter(text: string): string[] {
  const limit = 32768;
  const parts: string[] = [];
  let from = 0;
  while (text.length - from > limit) {
    let end = from + limit;
    const newline = text.slice(end - 4096, end).lastIndexOf("\n");
    if (newline >= 0) end = end - 4096 + newline + 1;
    else if (/[\uD800-\uDBFF\r]/.test(text[end - 1])) end--;
    parts.push(text.slice(from, end));
    from = end;
  }
  parts.push(text.slice(from));
  return parts;
}
