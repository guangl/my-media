import type {
  Viewing,
  WatchStateRequest,
  WatchStateResponse,
} from "../../../gen/mymedia/v1/system_pb";

export const periods = [
  { value: "all", label: "全部" },
  { value: "today", label: "今天" },
  { value: "week", label: "近 7 天" },
  { value: "month", label: "近 30 天" },
  { value: "custom", label: "自定义" },
] as const;
export type Period = (typeof periods)[number]["value"];
export type HistoryRange = Pick<WatchStateRequest, "historyFrom" | "historyUntil">;
export const selectionLimit = 100;

export function localDay(date: Date) {
  return [
    date.getFullYear(),
    String(date.getMonth() + 1).padStart(2, "0"),
    String(date.getDate()).padStart(2, "0"),
  ].join("-");
}

// The form includes both dates. The API excludes the start of the next local day,
// which can be 23 or 25 hours after midnight when daylight saving time changes.
export function historyRange(
  period: Period,
  today: string,
  first: string,
  last: string,
): HistoryRange | undefined {
  if (period === "all") return { historyFrom: 0, historyUntil: 0 };
  const start = new Date((period === "custom" ? first : today) + "T00:00:00");
  const end = new Date((period === "custom" ? last : today) + "T00:00:00");
  if (period === "custom") {
    if (
      first.length !== 10 ||
      last.length !== 10 ||
      localDay(start) !== first ||
      localDay(end) !== last ||
      first < "1970-01-01" ||
      first > last ||
      last > today
    )
      return;
  } else {
    start.setDate(start.getDate() - { today: 0, week: 6, month: 29 }[period]);
    start.setHours(0, 0, 0, 0);
  }
  end.setHours(24, 0, 0, 0);
  return { historyFrom: Math.max(0, start.getTime() / 1000), historyUntil: end.getTime() / 1000 };
}

export function historyByDay(pages: readonly Pick<WatchStateResponse, "records">[]) {
  const sessions = new Set<string>();
  const days = new Map<string, Viewing[]>();
  for (const { records } of pages) {
    for (const row of records) {
      if (!row.session || sessions.has(row.session)) continue;
      sessions.add(row.session);
      const day = localDay(new Date(row.startedUnix * 1000));
      const group = days.get(day);
      if (group) group.push(row);
      else days.set(day, [row]);
    }
  }
  return { sessions, days };
}

export function canHide(selected: readonly string[], sessions: ReadonlySet<string>) {
  return (
    selected.length > 0 &&
    selected.length <= selectionLimit &&
    new Set(selected).size === selected.length &&
    selected.every((id) => sessions.has(id))
  );
}
