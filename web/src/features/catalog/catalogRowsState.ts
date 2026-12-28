import type { CatalogItem } from "../../gen/mymedia/v1/system_pb";

export function mergeCatalogPages(pages: { items: CatalogItem[] }[], grouped: boolean) {
  const rows = new Map<string, CatalogItem>();
  for (const page of pages) {
    for (const item of page.items) rows.set(grouped ? item.workKey : item.id, item);
  }
  return Array.from(rows.values());
}

export function selectedRevisions(
  selection: CatalogItem[],
  items: CatalogItem[],
  next: Record<string, boolean>,
) {
  const selected = new Set(selection.map((item) => item.id));
  // Preserve the revision seen when each item was selected, even across refetches.
  return selection
    .filter((item) => next[item.id])
    .concat(items.filter((item) => next[item.id] && !selected.has(item.id)));
}
