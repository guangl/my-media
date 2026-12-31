import { expect, test } from "vitest";
import {
  audioPosition,
  cueTime,
  resumeTime,
  trackAt,
  trackBounds,
  trackStep,
} from "../../../src/features/music/tracks";

const tracks = [133n, 59133n, 120160n, 237000n].map((startMs) => ({ startMs }));

test("uses absolute CUE times and audio duration for the last track", () => {
  expect(trackBounds(tracks, 0, 300)).toEqual({ start: 0.133, end: 59.133, length: 59 });
  expect(trackBounds(tracks, 3, 300)).toEqual({ start: 237, end: 300, length: 63 });
  expect(trackBounds([{ startMs: 0n }], 0, 7.5)).toEqual({ start: 0, end: 7.5, length: 7.5 });
});

test("finds the active track before, on and across CUE boundaries", () => {
  expect([0, 59.132, 59.133, 120.16, 299, 23].map((second) => trackAt(tracks, second))).toEqual([
    0, 0, 1, 2, 3, 0,
  ]);
  expect(trackAt([{ startMs: 0n }], 5)).toBe(0);
});

test("resumes only a valid position inside the requested track", () => {
  expect(resumeTime("75.12", 59.133, 120.16)).toBe(75.12);
  for (const value of [null, "0", "bad", "Infinity", "59.132", "120.16", "800"]) {
    expect(resumeTime(value, 59.133, 120.16)).toBe(59.133);
  }
});

test("shows elapsed time without rounding a track into its successor", () => {
  expect([0, 59.99, 60, 3599.99, 3600, 7325.42, NaN].map(cueTime)).toEqual([
    "0:00",
    "0:59",
    "1:00",
    "59:59",
    "1:00:00",
    "2:02:05",
    "–:––",
  ]);
});

test("manual skips follow CUE order, then the queue, then the local repeat mode", () => {
  const changeFile = () => {};
  expect(trackStep(2, 3, true, changeFile)).toEqual({ index: 2 });
  expect(trackStep(3, 3, true, changeFile)).toEqual({ changeFile });
  expect(trackStep(-1, 1, false, changeFile)).toEqual({ changeFile });
  expect(trackStep(3, 3, true)).toEqual({ index: 0 });
  expect(trackStep(-1, 3, true)).toEqual({ index: 2 });
  expect(trackStep(1, 1, true)).toBeUndefined();
  expect(trackStep(-1, 3, false)).toBeUndefined();
  expect(trackStep(3, 3, false)).toBeUndefined();
});

test("audio progress and CUE number come from one millisecond sample within the probed duration", () => {
  expect(audioPosition(tracks, 59.13299, 300)).toEqual({ index: 0, positionMs: 59132 });
  expect(audioPosition(tracks, 59.133, 300)).toEqual({ index: 1, positionMs: 59133 });
  expect(audioPosition(tracks, 300.5, 300)).toEqual({ index: 3, positionMs: 300000 });
  expect(audioPosition(tracks, 1.999, 0)).toEqual({ index: 0, positionMs: 1999 });
});
