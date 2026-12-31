import { z } from "zod";
import type { CatalogFilterValues } from "./filters";

export const maxNameLength = 48;
const savedView = z.object({
  name: z.string().trim().min(1).max(maxNameLength),
  query: z.string(),
  caption: z.string(),
  missingOnly: z.boolean(),
  sort: z.string(),
});

export type SavedView = z.infer<typeof savedView>;

export function viewsKey(libraryId: string, grouped: boolean) {
  return "mymedia:catalog-views:v1:" + libraryId + (grouped ? ":works" : ":files");
}

export function readViews(key: string): SavedView[] {
  const raw = localStorage.getItem(key);
  if (!raw) return [];
  try {
    const views = new Map<string, SavedView>();
    for (const item of JSON.parse(raw)) {
      const parsed = savedView.safeParse(item);
      if (parsed.success) views.set(parsed.data.name, parsed.data);
    }
    return Array.from(views.values());
  } catch {
    return [];
  }
}

// Re-read before writing so edits in another tab survive while the dialog is open.
export function updateViews(key: string, name: string, filters?: CatalogFilterValues) {
  const remaining = readViews(key).filter((view) => view.name !== name);
  const views = filters ? [{ name, ...filters }, ...remaining] : remaining;
  if (views.length) localStorage.setItem(key, JSON.stringify(views));
  else localStorage.removeItem(key);
  return views;
}
