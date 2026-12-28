export type Film = {
  key: string;
  title: string;
  date: string;
  poster: string;
  future: boolean;
  versions: { id: string; path: string; playable: boolean }[];
};
export type Collection = {
  id: string;
  title: string;
  summary: string;
  poster: string;
  backdrop: string;
  custom: boolean;
  hidden: boolean;
  owned: number;
  missing: number;
  items: Film[];
};
export type Report = { revision: number; collapsed: boolean; groups: Collection[] };

export function missingKeys(items: Film[], states?: Record<string, string>) {
  return items
    .filter((f) => !f.versions.length && !f.future && f.date && states?.[f.key] === "缺失")
    .map((f) => f.key);
}

export function movieWall<T extends { id: string }>(
  items: T[],
  report: Report | undefined,
  merge: boolean,
) {
  if (!merge || !report) return { items, groups: [] };
  const positions = new Map(items.map((item, index) => [item.id, index]));
  const order = new Map<Collection, number>();
  const covered = new Set<string>();
  const groups = report.groups.filter((g) => {
    if (g.hidden || g.id.startsWith("av:")) return false;
    const ids = g.items.flatMap((f) => f.versions.map((v) => v.id));
    const first = ids.reduce(
      (index, id) => Math.min(index, positions.get(id) ?? Infinity),
      Infinity,
    );
    if (!Number.isFinite(first)) return false;
    order.set(g, first);
    for (const id of ids) covered.add(id);
    return true;
  });
  groups.sort((a, b) => (order.get(a) ?? 0) - (order.get(b) ?? 0));
  return { items: items.filter((i) => !covered.has(i.id)), groups };
}
