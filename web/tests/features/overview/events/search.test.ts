import { expect, test } from "vitest";
import {
  dateError,
  emptySearch,
  olderPage,
  ranges,
  timeWindow,
} from "../../../../src/features/overview/events/search";

test("supports open-ended dates and rejects impossible native picker values before ISO conversion", () => {
  const from = "2027-01-01T12:00";
  for (const filters of [{ from }, { until: from }, { from, until: "2027-01-01T13:30" }])
    expect(dateError({ ...emptySearch, ...filters })).toBeUndefined();
  for (const until of [from, "2026-12-30T10:00"])
    expect(dateError({ ...emptySearch, from, until })).toBe("结束时间需晚于起始时间。");
  for (const until of ["invalid", "275760-09-15T00:00", "10000-01-01T00:00"])
    expect(dateError({ ...emptySearch, until })).toBe("请输入有效的日期和时间。");
});

test("rolling windows use elapsed minutes up to the exclusive request timestamp", () => {
  expect(timeWindow(0)).toBe("");
  const now = Date.parse("2027-01-01T00:10:59.990Z");
  for (const [minutes] of ranges) {
    const params = new URLSearchParams(timeWindow(minutes, now));
    expect(Date.parse(params.get("until")!)).toBe(now);
    expect(Date.parse(params.get("from")!)).toBe(now - minutes * 60_000);
  }
});

test("page cursors pin the first row and follow ID gaps without retaining previously viewed rows", () => {
  const rows = Array.from({ length: 100 }, (_, i) => ({ id: 600 - 2 * i }));
  const second = olderPage(undefined, "q=scan", rows);
  expect(second).toEqual({ params: "q=scan", cursors: [601, 402] });
  const third = olderPage(
    second,
    "q=scan",
    rows.map(({ id }) => ({ id: id - 200 })),
  );
  expect(third).toEqual({ params: "q=scan", cursors: [601, 402, 202] });
  expect(olderPage(second, "q=scan", rows)).toBeUndefined();
  expect(olderPage(second, "q=scan", rows.slice(1))).toBeUndefined();
  expect(olderPage(third, "q=scan", [])).toBeUndefined();
  const firstHundred = Array.from({ length: 100 }, (_, i) => ({ id: 100 - i }));
  expect(olderPage(undefined, "", firstHundred)).toBeUndefined();
});

function rows(first: number, length = 100) {
  return Array.from({ length }, (_, index) => ({ id: first - index * 2 }));
}

test("presets use elapsed time across midnight and leave custom ranges untouched", () => {
  const now = Date.parse("2027-01-01T00:20:30.123+08:00");
  expect(timeWindow(0, now)).toBe("");
  expect(ranges.map(([minutes]) => minutes)).toEqual([15, 60, 1440, 10080]);
  for (const [minutes] of ranges) {
    const bounds = new URLSearchParams(timeWindow(minutes, now));
    expect(bounds.get("until")).toBe("2026-12-31T16:20:30.123Z");
    expect(Date.parse(bounds.get("from")!)).toBe(now - minutes * 60_000);
  }
});

test("pins the first page as well as older pages while new rows arrive", () => {
  const bounds = timeWindow(1440, Date.UTC(2027, 0, 1));
  const first = rows(900);
  const second = olderPage(undefined, bounds, first)!;
  const third = olderPage(second, bounds, rows(700))!;
  expect(third).toEqual({ params: bounds, cursors: [901, 702, 502] });
  expect(second.cursors).toEqual([901, 702]);
  const newest = rows(920, 310);
  const back = third.cursors
    .slice(0, -1)
    .map((cursor) => newest.filter((row) => row.id < cursor).slice(0, 100));
  expect(back).toEqual([first, rows(700)]);
});

test("stops at the last page and rejects non-advancing cursors", () => {
  expect(olderPage(undefined, "", [])).toBeUndefined();
  expect(olderPage(undefined, "", rows(200, 99))).toBeUndefined();
  expect(olderPage(undefined, "", rows(198))).toBeUndefined();
  const first = rows(210);
  const history = olderPage(undefined, "", first)!;
  expect(olderPage(history, "", first)).toBeUndefined();
});
