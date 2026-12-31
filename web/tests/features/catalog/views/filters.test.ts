import { expect, test } from "vitest";
import { catalogFilters, filterSummary } from "../../../../src/features/catalog/views/filters";

const criteria = { query: "  银河  ", caption: "no", missingOnly: true, sort: "added_desc" };

test("作品列表保留缺集条件并舍弃文件排序", () => {
  const filters = catalogFilters(criteria, true, false);
  expect(filters).toEqual({ ...criteria, query: "银河", sort: "" });
  expect(filterSummary(filters)).toBe("“银河” · 缺集 · 缺中文字幕");
  expect(filterSummary(catalogFilters({}, true, false))).toBe("全部作品");
});

test("文件列表只恢复支持的条件，本地识别库不启用字幕筛选", () => {
  const filters = catalogFilters(criteria, false, false);
  expect(filters).toEqual({ ...criteria, query: "银河", missingOnly: false });
  expect(filterSummary(filters)).toBe("“银河” · 缺中文字幕 · 入库时间 · 最新");
  expect(catalogFilters(criteria, false, true)).toEqual({ ...filters, caption: "" });
});

test("未知字幕条件和分集排序不会进入文件列表的请求", () => {
  expect(catalogFilters({ caption: "bad", sort: "episode_asc" }, false, false)).toEqual({
    query: "",
    caption: "",
    missingOnly: false,
    sort: "pinyin_asc",
  });
});
