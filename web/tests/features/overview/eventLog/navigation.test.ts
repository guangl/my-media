import { expect, test } from "vitest";
import {
  olderPage,
  ranges,
  recentBounds,
} from "../../../../src/features/overview/eventLog/navigation";

function rows(first: number, length = 100) {
  return Array.from({ length }, (_, index) => ({ id: first - index * 2 }));
}

test("presets use elapsed time across midnight and leave custom ranges untouched", () => {
  const now = Date.parse("2027-01-01T00:20:30.123+08:00");
  expect(recentBounds(0, now)).toBe("");
  expect(ranges.map(({ hours }) => hours)).toEqual([1, 24, 168]);
  for (const { hours } of ranges) {
    const bounds = new URLSearchParams(recentBounds(hours, now));
    expect(bounds.get("until")).toBe("2026-12-31T16:20:30.123Z");
    expect(Date.parse(bounds.get("from")!)).toBe(now - hours * 3600000);
  }
});

test("pins the first page as well as older pages while new rows arrive", () => {
  const bounds = recentBounds(24, Date.UTC(2027, 0, 1));
  const first = rows(900);
  const second = olderPage(undefined, bounds, first)!;
  const third = olderPage(second, bounds, rows(700))!;
  expect(third).toEqual({ bounds, cursors: [901, 702, 502] });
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
