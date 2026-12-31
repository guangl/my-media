import { create } from "@bufbuild/protobuf";
import { expect, test } from "vitest";
import {
  canHide,
  historyByDay,
  historyRange,
  localDay,
} from "../../../../src/features/viewing/history/model";
import { ViewingSchema } from "../../../../src/gen/mymedia/v1/system_pb";

test("history presets include today and use local calendar dates across year boundaries", () => {
  const today = "2027-01-01";
  expect(localDay(new Date(2027, 0, 1, 0, 1))).toBe(today);
  expect(historyRange("all", today, "", "")).toEqual({ historyFrom: 0, historyUntil: 0 });
  for (const [preset, days] of [
    ["today", 1],
    ["week", 7],
    ["month", 30],
  ] as const) {
    expect(historyRange(preset, today, "", "")).toEqual({
      historyFrom: new Date(2027, 0, 2 - days).getTime() / 1000,
      historyUntil: new Date(2027, 0, 2).getTime() / 1000,
    });
  }
});

test("single-day filters use the next local midnight even on daylight saving transitions", () => {
  for (const day of ["2024-03-10", "2024-11-03", "2024-02-29"]) {
    const start = new Date(day + "T00:00:00");
    const nextMidnight = new Date(start.getFullYear(), start.getMonth(), start.getDate() + 1);
    expect(historyRange("custom", "2027-01-01", day, day)).toEqual({
      historyFrom: start.getTime() / 1000,
      historyUntil: nextMidnight.getTime() / 1000,
    });
  }
});

test("invalid or incomplete custom dates never fall back to reading all history", () => {
  const today = "2027-01-01";
  for (const [start, end] of [
    ["", today],
    [today, ""],
    ["2026-02-29", today],
    ["2026-02-28", "2026-02-29"],
    [today, "2026-12-31"],
    [today, "2027-01-02"],
    ["1969-12-31", today],
    ["20000-01-01", "20000-01-01"],
  ]) {
    expect(historyRange("custom", today, start, end)).toBeUndefined();
  }
});

test("overlapping pages keep distinct sessions of the same video in local day groups", () => {
  const midnight = new Date(2027, 0, 1).getTime() / 1000;
  const record = (session: string, startedUnix: number) =>
    create(ViewingSchema, { itemId: "clip", session, startedUnix });
  const first = record("a", midnight + 1);
  const second = record("b", midnight);
  const third = record("c", midnight - 1);
  const { sessions, days } = historyByDay([
    { records: [first, second] },
    { records: [second, record("", midnight), third] },
  ]);
  expect([...sessions]).toEqual(["a", "b", "c"]);
  expect([...days]).toEqual([
    ["2027-01-01", [first, second]],
    ["2026-12-31", [third]],
  ]);
});

test("only a complete, current selection of one to one hundred sessions can be hidden", () => {
  const ids = Array.from({ length: 101 }, (_, index) => String(index));
  const sessions = new Set(ids);
  expect(canHide([], sessions)).toBe(false);
  expect(canHide(["0", "0"], sessions)).toBe(false);
  expect(canHide(["0", "gone"], sessions)).toBe(false);
  expect(canHide(["1"], sessions)).toBe(true);
  expect(canHide(ids.slice(1), sessions)).toBe(true);
  expect(canHide(ids, sessions)).toBe(false);
});
