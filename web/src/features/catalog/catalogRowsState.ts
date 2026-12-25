import type { CatalogItem } from "../../gen/mymedia/v1/system_pb";

export function mergeCatalogPages(pages: { items: CatalogItem[] }[], grouped: boolean) {
  return Array.from(
    new Map(pages.flatMap((p) => p.items).map((i) => [grouped ? i.workKey : i.id, i])).values(),
  );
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
