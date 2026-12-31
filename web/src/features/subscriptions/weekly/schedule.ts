import type { Item, Show, Snapshot, airSchedule } from "../model";

type Entry = { item: Item; time?: string };
type Day = { label: string; date?: string; entries: Entry[] };

export function followedAnime(items: Item[], shows: Snapshot["shows"]) {
  return items.filter((item) => {
    if (item.kind !== "anime" || !item.enabled || ["已完成", "已暂停"].includes(item.status))
      return false;
    const show = shows[item.id];
    return !show || (show.kind === "anime" && show.enabled);
  });
}

export function weeklySchedule(
  followed: Item[],
  shows: Snapshot["shows"],
  calendar: Show[],
  days: ReturnType<typeof airSchedule>["days"],
) {
  // Stored weekdays survive a season break or a move to another day. Only the
  // current calendar can place a show on a date, and only by its Bangumi ID.
  const slots = new Map<number, Show | null>();
  for (const slot of calendar) {
    if (
      slot.kind !== "anime" ||
      !Number.isSafeInteger(slot.bgm) ||
      slot.bgm <= 0 ||
      !Number.isInteger(slot.day) ||
      slot.day < 1 ||
      slot.day > 7
    )
      continue;
    const previous = slots.get(slot.bgm);
    if (previous === undefined) slots.set(slot.bgm, slot);
    else if (
      previous &&
      (previous.day !== slot.day ||
        previous.airTime !== slot.airTime ||
        previous.date !== slot.date ||
        previous.upcoming !== slot.upcoming)
    )
      slots.set(slot.bgm, null);
  }
  const week: Day[] = days.map(({ label, date, isoDate }, index) => ({
    label: (index === 0 ? "今天 · " : "") + label + " " + date,
    date: isoDate,
    entries: [],
  }));
  const unknown: Day = { label: "档期待确认", entries: [] };
  for (const item of followed) {
    const show = shows[item.id];
    const slot = slots.get(show?.bgm);
    const index = days.findIndex((day) => day.weekday === slot?.day);
    if (
      !slot ||
      index === -1 ||
      slot.upcoming ||
      show.upcoming ||
      [slot.date, show.releaseDate].some((date) => date && date > days[index].isoDate)
    ) {
      unknown.entries.push({ item });
      continue;
    }
    const time =
      slot.airTime && /^(?:[01]\d|2[0-3]):[0-5]\d$/.test(slot.airTime) ? slot.airTime : undefined;
    week[index].entries.push({ item, time });
  }
  for (const day of week) {
    day.entries.sort((a, b) => (a.time ?? "99").localeCompare(b.time ?? "99"));
  }
  return [...week, unknown].filter((day) => day.entries.length > 0);
}
