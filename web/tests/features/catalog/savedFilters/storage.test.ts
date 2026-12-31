import { afterEach, beforeEach, expect, test, vi } from "vitest";
import {
  filterScope,
  readFilters,
  updateFilters,
} from "../../../../src/features/catalog/savedFilters/model";

const scope = filterScope({ id: "a", kind: "anime" }, false, false);
const key = scope.key;
const view = { query: "银河", caption: "hard", missingOnly: false, sort: "added_asc" };

beforeEach(() => {
  const entries = new Map<string, string>();
  vi.stubGlobal("localStorage", {
    getItem: (key: string) => entries.get(key) ?? null,
    setItem: (key: string, value: string) => entries.set(key, value),
    removeItem: (key: string) => entries.delete(key),
  });
});

afterEach(() => {
  vi.unstubAllGlobals();
});

test("文件和作品分开保存，不同库不会看到彼此的搜索词", () => {
  expect(readFilters(scope)).toEqual([]);
  updateFilters(scope, "电影", view);
  expect(readFilters(filterScope({ id: "a", kind: "anime" }, true, false))).toEqual([]);
  expect(readFilters(filterScope({ id: "b", kind: "anime" }, false, false))).toEqual([]);
  expect(readFilters(scope)).toEqual([{ ...view, name: "电影" }]);
});

test("同名更新保留其他筛选，删完后清除对应的存储键", () => {
  updateFilters(scope, "电影", view);
  updateFilters(scope, "综艺", { ...view, query: "马戏团" });
  const next = { ...view, query: "星际" };
  expect(updateFilters(scope, "电影", next)?.changed).toBe(false);
  expect(updateFilters(scope, "电影", next, true)?.changed).toBe(true);
  expect(readFilters(scope)).toEqual([
    { ...next, name: "电影" },
    { ...view, name: "综艺", query: "马戏团" },
  ]);
  expect(updateFilters(scope, "电影")?.saved).toEqual([{ ...view, name: "综艺", query: "马戏团" }]);
  expect(updateFilters(scope, "综艺")?.saved).toEqual([]);
  expect(localStorage.getItem(key)).toBeNull();
});

test("损坏的本地内容不阻断浏览，同名只出现一次", () => {
  localStorage.setItem(key, "[");
  expect(readFilters(scope)).toEqual([]);
  localStorage.setItem(
    key,
    JSON.stringify([
      { ...view, name: "   " },
      { ...view, name: "旧格式", query: 123 },
      { ...view, name: "  星际" },
      { ...view, name: "星际", query: "更新", token: "unused" },
    ]),
  );
  expect(readFilters(scope)).toEqual([{ ...view, name: "星际", query: "更新" }]);
});
