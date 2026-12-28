import { expect, it } from "vitest";
import {
  airSchedule,
  withDownloadProgress,
  subscriptionFraction,
  quarterTitle,
  displayTitle,
  filterItems,
  indexSubscriptions,
  groupByWeekday,
} from "./model";
import type { Item, Show } from "./model";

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

const show: Show = { kind: "anime", title: "A", day: 1, bgm: 7, enabled: true };

it("同一编号按类型隔离，保留第一个订阅及其暂停状态", () => {
  const shows = {
    film: { ...show, kind: "movie" as const },
    first: { ...show, enabled: false },
    other: show,
  };
  const index = indexSubscriptions(shows, "anime");
  expect(index.size).toBe(1);
  expect(index.get(7)).toEqual({ id: "first", show: shows.first });
  expect(indexSubscriptions(shows, "series").size).toBe(0);
});

it("时间表稳定排序且不改动季度海报墙顺序", () => {
  const rows = [
    show,
    { ...show, bgm: 8, airTime: "20:30" },
    { ...show, bgm: 9, airTime: "07:00" },
    { ...show, bgm: 10, airTime: "07:00" },
    { ...show, day: 7, bgm: 11 },
  ];
  const days = groupByWeekday(rows);
  expect(days.get(1)?.map((s) => s.bgm)).toEqual([9, 10, 8, 7]);
  expect(days.get(7)).toEqual([rows[4]]);
  expect(rows.map((s) => s.bgm)).toEqual([7, 8, 9, 10, 11]);
});

it("只有明确的完成数和总数才绘制进度", () => {
  expect(subscriptionFraction("1 / 4")).toBe(0.25);
  expect(subscriptionFraction("0/12")).toBe(0);
  for (const text of ["等待入库", "2/0", "13/12", "1/2/3", "-1/3"]) {
    expect(subscriptionFraction(text)).toBeUndefined();
  }
});

it("仅显示本条私密订阅的活动下载进度", () => {
  const item: Item = {
    kind: "av",
    typeName: "AV 番号",
    title: "DEMO-123",
    id: "one",
    updated: 0,
    status: "下载中",
    image: "",
    enabled: true,
    progress: "等待入库",
  };
  const job = {
    key: "one",
    title: "私密视频",
    tag: "test",
    at: 1,
    state: "downloading",
    progress: 0.25,
    speed: 1048576,
  };
  const jobs = {
    job,
    other: { ...job, key: "two", progress: 0.5 },
    done: { ...job, state: "完成", at: 2, progress: 1 },
  };
  const failed = { ...item, status: "异常" };
  const [active, untouched] = withDownloadProgress([item, failed], jobs);
  expect(active.progress).toBe("25.0% · 1.00 MiB/s");
  expect(active.downloadFraction).toBe(0.25);
  expect(untouched).toBe(failed);
});
