import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { readViews, updateViews, viewsKey } from "../../../../src/features/catalog/views/storage";

const key = viewsKey("a", false);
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
  expect(readViews(key)).toEqual([]);
  updateViews(key, "电影", view);
  expect(readViews(viewsKey("a", true))).toEqual([]);
  expect(readViews(viewsKey("b", false))).toEqual([]);
  expect(readViews(key)).toEqual([{ ...view, name: "电影" }]);
});

test("同名更新保留其他筛选，删完后清除对应的存储键", () => {
  updateViews(key, "电影", view);
  updateViews(key, "综艺", { ...view, query: "马戏团" });
  const next = { ...view, query: "星际" };
  updateViews(key, "电影", next);
  expect(readViews(key)).toEqual([
    { ...next, name: "电影" },
    { ...view, name: "综艺", query: "马戏团" },
  ]);
  expect(updateViews(key, "电影")).toEqual([{ ...view, name: "综艺", query: "马戏团" }]);
  expect(updateViews(key, "综艺")).toEqual([]);
  expect(localStorage.getItem(key)).toBeNull();
});

test("损坏的本地内容不阻断浏览，同名只出现一次", () => {
  localStorage.setItem(key, "[");
  expect(readViews(key)).toEqual([]);
  localStorage.setItem(
    key,
    JSON.stringify([
      { ...view, name: "   " },
      { ...view, name: "旧格式", query: 123 },
      { ...view, name: "  星际" },
      { ...view, name: "星际", query: "更新", token: "unused" },
    ]),
  );
  expect(readViews(key)).toEqual([{ ...view, name: "星际", query: "更新" }]);
});
