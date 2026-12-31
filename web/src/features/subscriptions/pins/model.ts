import type { Item } from "../model";

export const pinsKey = "mymedia:subscription-pins:v1";
const titles = new Intl.Collator("zh-CN", { numeric: true, sensitivity: "base" });

export function readPins(): Set<string> {
  try {
    const saved: unknown = JSON.parse(localStorage.getItem(pinsKey) ?? "[]");
    if (Array.isArray(saved))
      return new Set(saved.filter((id): id is string => typeof id === "string" && !!id.trim()));
  } catch {
    // A damaged preference or unavailable storage must not block the subscription list.
  }
  return new Set();
}

export function writePins(pinned: ReadonlySet<string>) {
  try {
    if (pinned.size) localStorage.setItem(pinsKey, JSON.stringify([...pinned]));
    else localStorage.removeItem(pinsKey);
    return true;
  } catch {
    return false;
  }
}

// Use the complete snapshot so filtering never discards a pin for a hidden row.
export function togglePinnedId(items: Item[], pinned: ReadonlySet<string>, id: string) {
  const next = new Set(items.filter((r) => pinned.has(r.id)).map((r) => r.id));
  if (!next.delete(id)) next.add(id);
  return next;
}

export function orderSubscriptions(
  items: Item[],
  pinned: ReadonlySet<string>,
  onlyPinned: boolean,
  order: string,
) {
  if (!pinned.size && !onlyPinned && order === "default") return items;
  const rows = onlyPinned ? items.filter((r) => pinned.has(r.id)) : [...items];
  return rows.sort((a, b) => {
    const priority = Number(pinned.has(b.id)) - Number(pinned.has(a.id));
    if (priority) return priority;
    if (order === "title") return titles.compare(a.title, b.title);
    if (order === "updated" || order === "oldest") {
      // Undated subscriptions go last in either direction.
      if (!a.updated || !b.updated) return Number(!!b.updated) - Number(!!a.updated);
      return order === "updated" ? b.updated - a.updated : a.updated - b.updated;
    }
    return 0;
  });
}
