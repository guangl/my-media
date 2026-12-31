import { afterEach, beforeEach, expect, test, vi } from "vitest";
import {
  describe,
  filterScope,
  readFilters,
  writeFilters,
} from "../../../../src/features/catalog/savedFilters/model";

const library = { id: "a", kind: "anime" };
const files = filterScope(library, false, false);
const works = filterScope(library, true, false);
const episodes = filterScope(library, false, true);
const books = filterScope({ ...library, kind: "novel" }, false, false);
const preset = {
  name: "常用",
  query: "星河",
  caption: "track",
  missingOnly: false,
  sort: "size_desc",
};

beforeEach(() => {
  const store = new Map<string, string>();
  vi.stubGlobal("localStorage", {
    getItem: (key: string) => store.get(key) ?? null,
    setItem: (key: string, value: string) => store.set(key, value),
    removeItem: (key: string) => store.delete(key),
  });
});
afterEach(() => {
  vi.unstubAllGlobals();
});

test("saved filters stay within a library, media type and view", () => {
  expect(writeFilters(files, [preset])).toBe(true);
  expect(readFilters(files)).toEqual([preset]);
  for (const scope of [
    works,
    episodes,
    books,
    filterScope({ ...library, id: "b" }, false, false),
  ]) {
    expect(readFilters(scope)).toEqual([]);
  }
  expect(writeFilters(files, [])).toBe(true);
  expect(localStorage.getItem(files.key)).toBeNull();
});

test("malformed rows, unknown options and unrelated state are never applied", () => {
  for (const malformed of ["{", "null", "{}", "0"]) {
    localStorage.setItem(files.key, malformed);
    expect(readFilters(files)).toEqual([]);
  }
  localStorage.setItem(
    files.key,
    JSON.stringify([
      null,
      "text",
      {},
      { ...preset, name: " " },
      { ...preset, query: 1 },
      { ...preset, name: "first", sort: "episode_asc" },
      { ...preset, name: "second", missingOnly: true },
      { ...preset, name: "third", caption: "bogus" },
      { ...preset, name: "fourth", query: "bad\u0000text" },
      { ...preset, name: "fifth", missingOnly: 0 },
      { ...preset, name: " 常用 ", query: "  星河 ", season: "3", work: "other" },
      preset,
    ]),
  );
  expect(readFilters(files)).toEqual([preset]);
});

test("only episode lists allow episode order, only works allow gaps, local media cannot filter captions", () => {
  const byEpisode = { ...preset, sort: "episode_asc" };
  const gaps = { ...preset, missingOnly: true, sort: "" };
  const book = { ...preset, caption: "" };
  for (const scope of [files, works, episodes, books]) {
    writeFilters(scope, [
      preset,
      { ...byEpisode, name: "分集" },
      { ...gaps, name: "缺集" },
      { ...book, name: "书" },
    ]);
  }
  expect(readFilters(files)).toEqual([preset, { ...book, name: "书" }]);
  expect(readFilters(episodes)).toContainEqual({ ...byEpisode, name: "分集" });
  expect(readFilters(works)).toEqual([{ ...gaps, name: "缺集" }]);
  expect(readFilters(books)).toEqual([{ ...book, name: "书" }]);
  expect(describe(gaps)).toBe("「星河」 · 缺集 · 可切换中文");
  expect(describe(byEpisode)).toContain("集数顺序");
  expect(describe(preset)).toContain("文件最大");
  expect(describe({ query: "", caption: "", sort: "", missingOnly: false })).toBe("全部作品");
});

test("storage denial is distinct from an empty list and never reports a successful write", () => {
  vi.stubGlobal("localStorage", undefined);
  expect(readFilters(files)).toBeUndefined();
  expect(writeFilters(files, [preset])).toBe(false);
  expect(writeFilters(files, [])).toBe(false);
});

test("saved combinations are restored without accepting navigation or unknown keys", () => {
  const combined = { ...preset, criteria: { resolution: "4k", watch: "new" } };
  localStorage.setItem(
    files.key,
    JSON.stringify([combined, { ...combined, name: "bad", criteria: { workKey: "other" } }]),
  );
  expect(readFilters(files)).toEqual([combined]);
  expect(describe(combined)).toContain("未观看 · 4K 及以上");
  localStorage.setItem(books.key, JSON.stringify([{ ...combined, caption: "" }]));
  expect(readFilters(books)).toEqual([]);
});
