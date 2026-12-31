import { afterEach, expect, test, vi } from "vitest";
import {
  chapterPosition,
  defaults,
  loadAppearance,
  resume,
  saveAppearance,
  savePosition,
  searchChapters,
  splitChapter,
} from "../../../src/features/novels/reading";

afterEach(() => vi.unstubAllGlobals());

function fakeStorage() {
  const values = new Map<string, string>();
  vi.stubGlobal("localStorage", {
    setItem: (key: string, value: string) => values.set(key, value),
    getItem: (key: string) => values.get(key) ?? null,
  });
}

test("matching chapter names keep their original zero-based positions across volumes", () => {
  const units = [
    { group: "第一卷 港口", title: "第一章 夜雨" },
    { group: "第二卷 北岸", title: "第一章 天明" },
    { group: "", title: "OPS/PartA.xhtml" },
  ];
  expect(searchChapters(units, "  ")).toEqual([0, 1, 2]);
  expect(searchChapters(units, "第一章")).toEqual([0, 1]);
  expect(searchChapters(units, "北岸　第一章")).toEqual([1]);
  expect(searchChapters(units, "２")).toEqual([1]);
  expect(searchChapters(units, "partA")).toEqual([2]);
  expect(searchChapters(units, "雨 北岸")).toEqual([]);
});

test("a long chapter preserves prefaces, newlines and Unicode across bounded sections", () => {
  const intro = "前言\r\n第一章\n";
  const body = intro + "文".repeat(30000) + "\r\n" + "字".repeat(40000);
  const sections = splitChapter(body);
  expect(sections[0]).toBe(intro + "文".repeat(30000) + "\r\n");
  expect(sections.join("")).toBe(body);
  expect(sections.every((s) => s.length > 0 && s.length <= 32768)).toBe(true);
  const prefix = "a".repeat(32767);
  for (const ending of ["🪶", "\r\n"]) {
    expect(splitChapter(prefix + ending + "尾声")).toEqual([prefix, ending + "尾声"]);
  }
  expect(splitChapter("书".repeat(32768))).toHaveLength(1);
});

test("the last position is scoped to a book, revision, chapter and existing section", () => {
  fakeStorage();
  const saved = { revision: "3", chapter: 10, part: 1, fraction: 0.45 };
  const start = { part: 0, fraction: 0 };
  savePosition("book", saved);
  expect(resume("book", "3", 10, 3)).toEqual({ part: 1, fraction: 0.45 });
  expect(resume("other", "3", 10, 3)).toEqual(start);
  expect(resume("book", "4", 10, 3)).toEqual(start);
  expect(resume("book", "3", 11, 3)).toEqual(start);
  expect(resume("book", "3", 10, 1)).toEqual(start);
  savePosition("book", { ...saved, fraction: 1.2 });
  expect(resume("book", "3", 10, 3)).toEqual(start);
});

test("appearance persists but invalid sizes, broken JSON and unavailable storage are safe", () => {
  fakeStorage();
  const settings = { size: 21, spacing: "loose", theme: "paper" } as const;
  saveAppearance(settings);
  expect(loadAppearance()).toEqual(settings);
  saveAppearance({ ...settings, size: 999 });
  expect(loadAppearance()).toEqual(defaults);
  vi.stubGlobal("localStorage", { getItem: () => "{" });
  expect(loadAppearance()).toEqual(defaults);
  vi.stubGlobal("localStorage", undefined);
  expect(() => saveAppearance(settings)).not.toThrow();
  expect(loadAppearance()).toEqual(defaults);
  expect(resume("book", "3", 10, 3)).toEqual({ part: 0, fraction: 0 });
});

test("resumes a whole-chapter fraction in the right section, including the end", () => {
  expect(chapterPosition(0, 3)).toEqual({ part: 0, fraction: 0 });
  expect(chapterPosition(0.5, 3)).toEqual({ part: 1, fraction: 0.5 });
  expect(chapterPosition(0.75, 4)).toEqual({ part: 3, fraction: 0 });
  expect(chapterPosition(15 / 22, 22)).toEqual({ part: 15, fraction: 0 });
  expect(chapterPosition(1, 3)).toEqual({ part: 2, fraction: 1 });
});
