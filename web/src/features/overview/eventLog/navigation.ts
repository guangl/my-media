export const ranges = [
  { hours: 1, label: "最近 1 小时" },
  { hours: 24, label: "最近 24 小时" },
  { hours: 168, label: "最近 7 天" },
];

export const emptyFilters = { category: "", level: "", q: "", from: "", until: "", hours: 0 };

// Resolve once per request. Reading, pagination and export must use the same bounds.
export function recentBounds(hours: number, now: number) {
  if (!hours) return "";
  const bounds = new URLSearchParams({
    from: new Date(now - hours * 3600000).toISOString(),
    until: new Date(now).toISOString(),
  });
  return "&" + bounds.toString();
}

export type History = {
  cursors: number[];
  bounds: string;
};

export function olderPage(
  history: History | undefined,
  bounds: string,
  rows: { id: number }[],
): History | undefined {
  if (rows.length < 100) return;
  // The server uses id < before. Anchor even the first page so new arrivals
  // cannot displace rows when going back. Keep only cursors, not cached pages.
  const previous = history?.cursors ?? [rows[0].id + 1];
  const before = rows[rows.length - 1].id;
  if (before <= 0 || before >= previous[previous.length - 1]) return;
  return { bounds, cursors: [...previous, before] };
}
