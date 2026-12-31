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

function sorted(items: Item[], order: WatchlistOrder) {
  if (order === "默认排序") return items;
  if (order === "作品名称") {
    return items.slice().sort((a, b) => titles.compare(workTitle(a), workTitle(b)));
  }
  // Unknown update times follow all dated entries in both directions.
  return items.slice().sort((a, b) => {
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
  },
) {
  const matches = filterItems(items, filters.text, filters.type, filters.status);
  const flagged = matches.filter(needsAttention);
  return {
    rows: sorted(filters.attention ? flagged : matches, filters.order),
    attentionCount: flagged.length,
  };
}
