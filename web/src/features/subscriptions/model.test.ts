import { expect, it } from "vitest";
import { airSchedule, quarterTitle, displayTitle, filterItems } from "./model";
import type { Item } from "./model";

it("只隐藏标题末尾的年份和媒体库编号", () => {
  expect(displayTitle("1984 (2026) [tmdbid=123]")).toBe("1984");
  expect(displayTitle("作品（2025）")).toBe("作品");
  expect(displayTitle("2001 太空漫游")).toBe("2001 太空漫游");
  expect(displayTitle("作品 第 2 季")).toBe("作品 第 2 季");
});
it("按作品、类型和状态筛选，无需播出日或季集信息", () => {
  const common = { image: "", enabled: true, updated: 0, status: "订阅中" };
  const items: Item[] = [
    { ...common, id: "1", title: "作品 A", kind: "movie", typeName: "电影", progress: "等待入库" },
    { ...common, id: "2", title: "作品 B", kind: "novel", typeName: "小说", progress: "第 43 章" },
  ];
  expect(filterItems(items, "作品", "电影", "")).toEqual([items[0]]);
  expect(filterItems(items, "b", "", "订阅中")).toEqual([items[1]]);
});
it("按北京时间滚动七天并跨年切换季度", () => {
  const schedule = airSchedule(Date.parse("2026-12-26T14:58:00Z"));
  expect(schedule.clock).toBe("22:58");
  expect(schedule.days[0].label).toBe("周六");
  expect(schedule.days[6].date).toBe("01/01");
  expect(quarterTitle(schedule.quarter + 1)).toBe("2027 冬季");
  expect(quarterTitle(airSchedule(Date.parse("2026-12-31T16:00:00Z")).quarter - 1)).toBe(
    "2026 秋季",
  );
});
