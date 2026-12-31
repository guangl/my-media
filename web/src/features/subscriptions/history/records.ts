import type { Snapshot } from "../model";
import { searchText } from "../model";

type Events = Snapshot["events"];
type Filters = { keyword: string; from: string; until: string };

const localTime = new Intl.DateTimeFormat("zh-CN", {
  dateStyle: "short",
  timeStyle: "medium",
  hour12: false,
});

export function eventTime(at: number) {
  const date = new Date(at * 1000);
  return Number.isFinite(date.getTime()) ? localTime.format(date) : "时间未知";
}

export function filterEvents(events: Events, { keyword, from, until }: Filters) {
  // datetime-local values have no offset. Parse them in the same zone used for display.
  const start = from ? Date.parse(from) : -Infinity;
  const end = until ? Date.parse(until) : Infinity;
  if (!(start < end)) return;
  const term = searchText(keyword);
  return events.filter(({ at, text }) => {
    const time = at * 1000;
    if ((from || until) && !(time >= start && time < end)) return false;
    return term ? searchText(text).includes(term) : text.includes(keyword.trim());
  });
}

// The shared subscription snapshot can also hold private identifiers and paths.
export function eventLines(events: Events) {
  return events
    .map(({ at, text }) => eventTime(at) + "\t" + text.replace(/[\r\n\t]+/g, " "))
    .join("\n");
}

export function downloadEvents(events: Events) {
  const link = document.createElement("a");
  link.href = URL.createObjectURL(
    new Blob([eventLines(events)], { type: "text/plain;charset=utf-8" }),
  );
  link.download = "片屿-订阅运行记录.txt";
  link.click();
  setTimeout(() => URL.revokeObjectURL(link.href), 1000);
}
