import { watchlist } from "../../../src/features/subscriptions/watchlist/model";
import { expect, it } from "vitest";
import {
  airSchedule,
  withDownloadProgress,
  subscriptionFraction,
  subscriptionNotices,
  subscriptionProgress,
  quarterTitle,
  displaySummary,
  displayTitle,
  filterItems,
  indexSubscriptions,
  groupByWeekday,
} from "../../../src/features/subscriptions/model";
import type { Item, Show } from "../../../src/features/subscriptions/model";

it("来源警告与缺集进度同时显示，失败原因优先于警告", () => {
  const warnings = ["蜜柑 · 来源 HTTP 503", "来源 2 · 来源请求超时"];
  const item = {
    kind: "anime",
    status: "待补齐",
    progress: "2 / 12 集",
    hint: "缺少第 3 集",
    warnings,
  } as const;
  expect(subscriptionNotices(item)).toEqual(warnings);
  expect(subscriptionProgress(item)).toBe("已入库 2 / 12 集 · 缺第 3 集");
  const failure = "第 3 集 · 下载目录尚未同步";
  expect(subscriptionNotices({ status: "异常", hint: failure, warnings })).toEqual([
    failure,
    ...warnings,
  ]);
  expect(subscriptionNotices({ status: "异常" })).toEqual(["未记录具体失败原因"]);
  expect(subscriptionNotices({ status: "订阅中" })).toEqual([]);
});

it("统一剧集入库进度，缺集提示只附在补齐状态下", () => {
  const item = { kind: "anime", status: "订阅中", progress: "12 / 25 集" } as const;
  expect(subscriptionProgress(item)).toBe("已入库 12 / 25 集");
  expect(subscriptionProgress({ ...item, progress: "已入库 24 集" })).toBe("已入库 24 集");
  expect(subscriptionProgress({ ...item, status: "已完成", progress: "12 / 12 集" })).toBe(
    "已入库 12 / 12 集",
  );
  expect(
    subscriptionProgress({
      ...item,
      status: "待补齐",
      progress: "已入库 11 集",
      hint: "缺少第 12 集",
    }),
  ).toBe("已入库 11 集 · 缺第 12 集");
  expect(subscriptionProgress({ ...item, kind: "av", progress: "79.0% · 1 MiB/s" })).toBe(
    "79.0% · 1 MiB/s",
  );
});

it("作品资料隐藏附加的简介原文，保留正文分段", () => {
  expect(displaySummary("第一段\n第二段\r\n\r\n[简介原文]\r\n原文")).toBe("第一段\n第二段");
  expect(displaySummary("[简介原文]\n原文")).toBe("");
  expect(displaySummary("普通简介")).toBe("普通简介");
});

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
  const [partial] = withDownloadProgress([item], { job: { ...job, progress: 0.99999 } });
  expect(partial.progress).toBe("99.9% · 1.00 MiB/s");
  const [waiting] = withDownloadProgress([item], {
    job: { ...job, progress: 1, state: "stoppedUP" },
  });
  expect(waiting.progress).toBe("100.0%");
  expect(waiting.downloadStatus).toBe("等待入库");
  expect(waiting.status).toBe("下载中");
  const [checking] = withDownloadProgress([item], {
    job: { ...job, progress: 1, state: "checkingUP" },
  });
  expect(checking.downloadStatus).toBe("校验中");
});

it("可在筛选后按更新时间或中文名称自然排序，保留原始顺序和对象", () => {
  const common: Item = {
    id: "1",
    kind: "series",
    typeName: "电视剧",
    title: "夜航 10",
    updated: 20,
    enabled: true,
    status: "订阅中",
    image: "",
    progress: "",
  };
  const items = [
    common,
    { ...common, id: "2", title: "夜航 2", updated: 0 },
    { ...common, id: "3", title: "春日", updated: 30, enabled: false },
  ];
  const original = [...items];
  const ordered = (
    text: string,
    type: string,
    status: string,
    order: "最近更新" | "作品名称" | "默认排序",
  ) => watchlist(items, { text, type, status, order, attention: false }).rows;
  expect(ordered("", "", "", "最近更新").map((item) => item.id)).toEqual(["3", "1", "2"]);
  expect(ordered("", "", "", "作品名称").map((item) => item.id)).toEqual(["3", "2", "1"]);
  expect(ordered("夜航", "电视剧", "订阅中", "作品名称")).toEqual([original[1], original[0]]);
  expect(ordered("", "", "", "默认排序")).toEqual(original);
});
