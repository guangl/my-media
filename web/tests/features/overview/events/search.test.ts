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
