import { expect, it } from "vitest";
import {
  eventLines,
  eventTime,
  filterEvents,
} from "../../../../src/features/subscriptions/history/records";

const all = { keyword: "", from: "", until: "" };
const midnight = new Date(2027, 0, 1).getTime() / 1000;
const events = [
  { at: midnight + 60, text: "系统 · 下载暂存清理未完成，请核对下载任务 A-123" },
  { at: midnight + 59, text: "光年 · 第 2 集已入库" },
  { at: midnight, text: "光年 · 第 1 集已入库" },
  { at: midnight - 1, text: "光年 · 保存订阅" },
];

it("按本地时间含起不含止，允许跨年和单边时间范围", () => {
  const from = "2027-01-01T00:00";
  const until = "2027-01-01T00:01";
  expect(filterEvents(events, { ...all, from, until })).toEqual(events.slice(1, 3));
  expect(filterEvents(events, { ...all, from })).toEqual(events.slice(0, 3));
  expect(filterEvents(events, { ...all, until: from })).toEqual(events.slice(3));
  expect(filterEvents(events, { from: "2026-12-31T23:59", until, keyword: "光年" })).toEqual(
    events.slice(1),
  );
});

it("按标题、消息或编号筛选，兼容全角、标点和大小写，保留原顺序与重复项", () => {
  expect(filterEvents(events, { ...all, keyword: " ａ１２３ " })).toEqual(events.slice(0, 1));
  expect(filterEvents(events, { ...all, keyword: "光 年" })).toEqual(events.slice(1));
  expect(filterEvents(events, { ...all, keyword: "第2集" })).toEqual(events.slice(1, 2));
  expect(filterEvents(events, { ...all, keyword: "-" })).toEqual(events.slice(0, 1));
  expect(filterEvents([...events, events[3]], all)).toEqual([...events, events[3]]);
});

it("空结果与无效时间范围分别处理，错误的范围不可导出", () => {
  expect(filterEvents([], all)).toEqual([]);
  expect(filterEvents(events, { ...all, keyword: "未找到" })).toEqual([]);
  const from = "2027-01-01T00:00";
  for (const until of [from, "2026-12-31T23:59", "invalid"]) {
    expect(filterEvents(events, { ...all, from, until })).toBeUndefined();
  }
});

it("导出全部匹配记录，只输出本地时间和单行文本，不附带私密字段或未命中记录", () => {
  const rows = Array.from({ length: 25 }, (_, i) => ({
    at: midnight + i,
    text: "星河\t·\r\n第 " + i + " 集",
    path: "/private/media",
    token: "private-token",
  }));
  const matches = filterEvents([...rows, ...events], { ...all, keyword: "星河" });
  const lines = eventLines(matches ?? []).split("\n");
  expect(lines).toEqual(rows.map(({ at }, i) => eventTime(at) + "\t星河 · 第 " + i + " 集"));
  expect(eventTime(midnight)).toContain("00:00:00");
  expect(eventTime(Number.NaN)).toBe("时间未知");
});
