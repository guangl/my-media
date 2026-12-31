import { expect, it } from "vitest";
import type { Item } from "../../../../src/features/subscriptions/model";
import {
  needsAttention,
  updatedAt,
  watchlist,
  workTitle,
} from "../../../../src/features/subscriptions/watchlist/model";

const item: Item = {
  id: "a",
  title: "车站 10",
  kind: "anime",
  typeName: "番剧",
  enabled: true,
  updated: 10,
  status: "订阅中",
  image: "",
  progress: "1 / 3 集",
};
const defaults = {
  text: "",
  type: "",
  status: "",
  attention: false,
  order: "默认排序",
} as const;

it("只关注已启用的异常和待补齐作品，排除已排队、暂停和仅有预取提示的作品", () => {
  for (const status of ["异常", "待补齐"]) {
    expect(needsAttention({ ...item, status })).toBe(true);
    expect(needsAttention({ ...item, status, enabled: false })).toBe(false);
  }
  for (const status of ["订阅中", "待发行", "已完成", "下载中", "补齐排队中", "已暂停"]) {
    expect(
      needsAttention({
        ...item,
        status,
        hint: "上次检查异常",
        preparation: { metadata: "来源未返回可核实的资料", subtitles: "查询中" },
      }),
    ).toBe(false);
  }
});

it("按当前搜索、类型和状态统计需要关注的作品，保持默认顺序并反映刷新", () => {
  const missing = { ...item, id: "b", title: "车站 ２", status: "待补齐" };
  const other = { ...item, id: "c", typeName: "电影", kind: "movie" as const, status: "异常" };
  const paused = { ...missing, id: "d", enabled: false };
  const list = [other, item, paused, missing];
  const all = watchlist(list, defaults);
  expect(all.rows).toBe(list);
  expect(all.attentionCount).toBe(2);
  const attention = { ...defaults, attention: true };
  expect(watchlist(list, attention).rows).toEqual([other, missing]);
  expect(watchlist(list, { ...attention, type: "番剧" })).toEqual({
    rows: [missing],
    attentionCount: 1,
  });
  expect(watchlist(list, { ...attention, status: "异常" }).rows).toEqual([other]);
  const query = { ...defaults, text: "车站-2" };
  expect(watchlist(list, query)).toEqual({ rows: [paused, missing], attentionCount: 1 });
  expect(watchlist(list, { ...query, attention: true }).rows).toEqual([missing]);
  expect(watchlist([other, item, paused], { ...query, attention: true })).toEqual({
    rows: [],
    attentionCount: 0,
  });
});

it("两种更新排序都把未知时间置后，同一时间保持服务端顺序，不改动原始数据", () => {
  const list = [
    { ...item, id: "unknown", updated: 0 },
    item,
    { ...item, id: "b", updated: 20 },
    { ...item, id: "c", updated: 20 },
    { ...item, id: "invalid", updated: NaN },
  ];
  expect(updatedAt(item)).toBe(10000);
  for (const updated of [0, -1, NaN, Infinity, Number.MAX_SAFE_INTEGER]) {
    expect(updatedAt({ ...item, updated })).toBeUndefined();
  }
  const recent = watchlist(list, { ...defaults, order: "最近更新" });
  const oldest = watchlist(list, { ...defaults, order: "最久未更新" });
  expect(recent.rows.map((r) => r.id)).toEqual(["b", "c", "a", "unknown", "invalid"]);
  expect(oldest.rows.map((r) => r.id)).toEqual(["a", "b", "c", "unknown", "invalid"]);
  expect(list.map((r) => r.id)).toEqual(["unknown", "a", "b", "c", "invalid"]);
});

it("按界面显示的作品名称自然排序，保留电影年份，同名作品保留原先的相对顺序", () => {
  const list = [
    { ...item, id: "a", title: "车站 10" },
    { ...item, id: "b", title: "车站 2 [tmdbid=9]" },
    { ...item, id: "c", title: "车站 2 (2020)" },
    { ...item, id: "d", title: "车站 2 (2018)", kind: "movie" as const },
  ];
  const { rows } = watchlist(list, { ...defaults, order: "作品名称" });
  expect(rows.map((r) => r.id)).toEqual(["b", "c", "d", "a"]);
  expect(rows.map(workTitle)).toEqual(["车站 2", "车站 2", "车站 2 (2018)", "车站 10"]);
});

it("置顶与需要关注叠加使用时，批量管理和计数只包含筛选内的项目", () => {
  const pending = { ...item, id: "b", status: "待补齐" };
  const failed = { ...item, id: "c", status: "异常" };
  const pinned = new Set(["a", "c"]);
  expect(
    watchlist([pending, item, failed], { ...defaults, attention: true, pinned, onlyPinned: true }),
  ).toEqual({ rows: [failed], attentionCount: 1 });
});
