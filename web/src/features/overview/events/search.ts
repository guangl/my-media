export const emptySearch = { category: "", level: "", q: "", from: "", until: "", minutes: 0 };

export const ranges = [
  [15, "最近 15 分钟"],
  [60, "最近 1 小时"],
  [1440, "最近 24 小时"],
  [10080, "最近 7 天"],
] as const;

export function dateError({ from, until, minutes }: typeof emptySearch) {
  if (minutes) return;
  for (const value of [from, until]) {
    if (value && (!Number.isFinite(Date.parse(value)) || new Date(value).getFullYear() > 9999))
      return "请输入有效的日期和时间。";
  }
  if (from && until && Date.parse(from) >= Date.parse(until)) return "结束时间需晚于起始时间。";
}

// Resolve relative time at request time. Keep the exact bounds with the
// returned page, so historical navigation and exports use the same interval.
export function timeWindow(minutes: number, now = Date.now()) {
  if (!minutes) return "";
  const range = new URLSearchParams({
    from: new Date(now - minutes * 60_000).toISOString(),
    until: new Date(now).toISOString(),
  });
  return "&" + range;
}

export type LogHistory = {
  params: string;
  cursors: number[];
};

export function olderPage(
  history: LogHistory | undefined,
  params: string,
  rows: { id: number }[],
): LogHistory | undefined {
  // The API reads IDs strictly below the cursor. Anchor even the first
  // page, so going back doesn't skip records if new logs have arrived.
  if (rows.length < 100) return;
  const head = rows[0].id + 1;
  const before = rows[rows.length - 1].id;
  if (!Number.isSafeInteger(head) || before <= 1 || before >= (history?.cursors.at(-1) ?? head))
    return;
  return { params, cursors: [...(history?.cursors ?? [head]), before] };
}
