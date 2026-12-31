import type { Item } from "../model";

export const pinsKey = "mymedia:subscription-pins:v1";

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
