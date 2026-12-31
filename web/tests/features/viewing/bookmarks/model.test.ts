import { expect, test } from "vitest";
import {
  draftFor,
  filterMarks,
  markTime,
  newMark,
  validateMark,
} from "../../../../src/features/viewing/bookmarks/model";

const point = newMark("point", "film", "星河", 62.125);
const clip = {
  ...newMark("clip", "episode", "山海"),
  start: 12.3456789123,
  end: 66.75,
  name: "片尾",
  note: "OST 第二段",
  revision: 4,
};

test("filters loaded bookmarks by type and searches the video, name and notes", () => {
  const marks = [point, clip];
  expect(filterMarks(marks, "all", "")).toEqual(marks);
  expect(filterMarks(marks, "point", "星河")).toEqual([point]);
  expect(filterMarks(marks, "point", "片尾")).toEqual([]);
  expect(filterMarks(marks, "clip", " ost ")).toEqual([clip]);
  expect(filterMarks(marks, "all", "片尾")).toEqual([clip]);
});

test("supports elapsed seconds and minute or hour timestamps with fractional seconds", () => {
  const draft = draftFor(point);
  expect(draft).toEqual({ start: "62.125", end: "", name: "", note: "" });
  expect(validateMark(point, draft).value).toEqual({ ...point, revision: 0, end: 0 });
  expect(validateMark(point, { ...draft, start: " 92：01.5 ", end: "1:32:03.25" }).value).toEqual({
    ...point,
    start: 5521.5,
    end: 5523.25,
  });
  expect(validateMark(point, { ...draft, start: "0", end: "72.5" }).value).toMatchObject({
    start: 0,
    end: 72.5,
  });
});

test("editing notes preserves the original revision and precision while clearing an end makes a point", () => {
  const draft = { ...draftFor(clip), note: "新备注" };
  expect(validateMark(clip, draft).value).toEqual({ ...clip, note: "新备注" });
  expect(validateMark(clip, { ...draft, end: " " }).value).toMatchObject({
    start: clip.start,
    end: 0,
  });
  expect(clip.note).toBe("OST 第二段");
});

test("checks invalid times and non-increasing intervals before a request", () => {
  const draft = draftFor(point);
  for (const start of [
    "",
    "-1",
    "1::03",
    "1:2:3:4",
    "1:60",
    "1:60:04",
    "2.2:02",
    "2e4",
    "9".repeat(400),
  ]) {
    const { value, errors } = validateMark(point, { ...draft, start });
    expect(errors.start).toBeTruthy();
    expect(value).toBeUndefined();
  }
  for (const end of ["-1", "0", "62.125", "1:02", "1:70"]) {
    const { value, errors } = validateMark(point, { ...draft, end });
    expect(errors.end).toBeTruthy();
    expect(value).toBeUndefined();
  }
});

test("counts Unicode code points like the service and rejects null bytes", () => {
  const draft = { ...draftFor(point), name: "🌙".repeat(120), note: "🌊".repeat(2000) };
  expect(validateMark(point, draft).value).toBeDefined();
  for (const suffix of ["字", "\0"]) {
    const { errors, value } = validateMark(point, {
      ...draft,
      name: suffix === "\0" ? suffix : draft.name + suffix,
      note: suffix === "\0" ? suffix : draft.note + suffix,
    });
    expect(errors.name).toBeTruthy();
    expect(errors.note).toBeTruthy();
    expect(value).toBeUndefined();
  }
});

test("displays fractional seconds and carries a rounded millisecond into the next minute", () => {
  expect(markTime(point)).toBe("01:02.125");
  expect(markTime(clip)).toBe("00:12.346 – 01:06.750");
  expect(markTime({ ...point, start: 3599.9999 })).toBe("1:00:00");
});
