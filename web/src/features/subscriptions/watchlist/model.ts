import { displayTitle, filterItems } from "../model";
import type { Item } from "../model";

export const watchlistOrders = ["默认排序", "最近更新", "最久未更新", "作品名称"] as const;
export type WatchlistOrder = (typeof watchlistOrders)[number];

const maxDateSeconds = 8.64e12;
const titles = new Intl.Collator("zh-CN", { numeric: true, sensitivity: "base" });

export function needsAttention(item: Item): boolean {
  return item.enabled === true && (item.status === "异常" || item.status === "待补齐");
}

export function workTitle(item: Item) {
  return item.kind === "movie" ? item.title : displayTitle(item.title);
}

export function updatedAt(item: Item) {
  return item.updated > 0 && item.updated <= maxDateSeconds ? item.updated * 1000 : undefined;
}

export function orderSubscriptions(
  items: Item[],
  pinned: ReadonlySet<string>,
  onlyPinned: boolean,
  order: WatchlistOrder,
) {
  const rows = onlyPinned ? items.filter((item) => pinned.has(item.id)) : items;
  if (order === "默认排序" && (!pinned.size || onlyPinned)) return rows;
  return rows.slice().sort((a, b) => {
    const priority = Number(pinned.has(b.id)) - Number(pinned.has(a.id));
    if (priority || order === "默认排序") return priority;
    if (order === "作品名称") return titles.compare(workTitle(a), workTitle(b));
    // Unknown update times follow all dated entries in both directions.
    const left = updatedAt(a);
    const right = updatedAt(b);
    if (left === undefined || right === undefined) {
      return Number(left === undefined) - Number(right === undefined);
    }
    return order === "最近更新" ? right - left : left - right;
  });
}

export function watchlist(
  items: Item[],
  filters: {
    text: string;
    type: string;
    status: string;
    attention: boolean;
    order: WatchlistOrder;
    pinned?: ReadonlySet<string>;
    onlyPinned?: boolean;
  },
) {
  const matches = orderSubscriptions(
    filterItems(items, filters.text, filters.type, filters.status),
    filters.pinned ?? new Set(),
    !!filters.onlyPinned,
    filters.order,
  );
  const flagged = matches.filter(needsAttention);
  return {
    rows: filters.attention ? flagged : matches,
    attentionCount: flagged.length,
  };
}
