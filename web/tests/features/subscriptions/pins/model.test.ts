import { afterEach, expect, it, vi } from "vitest";
import { filterItems } from "../../../../src/features/subscriptions/model";
import type { Item } from "../../../../src/features/subscriptions/model";
import { orderSubscriptions } from "../../../../src/features/subscriptions/watchlist/model";
import {
  pinsKey,
  readPins,
  togglePinnedId,
  writePins,
} from "../../../../src/features/subscriptions/pins/model";

afterEach(() => vi.unstubAllGlobals());

const base: Item = {
  id: "a",
  title: "夜航",
  kind: "movie",
  image: "",
  typeName: "电影",
  enabled: true,
  status: "订阅中",
  updated: 0,
  progress: "",
};
const items: Item[] = [
  base,
  { ...base, id: "b", title: "星河 10", updated: 12 },
  { ...base, id: "c", title: "星河 2", updated: 10 },
  {
    ...base,
    id: "d",
    title: "星河 1",
    updated: 10,
    status: "待补齐",
    kind: "anime",
    typeName: "番剧",
  },
];
const ids = (rows: Item[]) => rows.map((r) => r.id);

it("保留服务端默认顺序，置顶和取消置顶不改变原始快照", () => {
  const pinned = new Set(["d", "b", "gone"]);
  expect(orderSubscriptions(items, new Set(), false, "默认排序")).toBe(items);
  expect(ids(orderSubscriptions(items, pinned, false, "默认排序"))).toEqual(["b", "d", "a", "c"]);
  const next = togglePinnedId(items, pinned, "b");
  expect(next).toEqual(new Set(["d"]));
  expect(togglePinnedId(items, next, "a")).toEqual(new Set(["a", "d"]));
  expect(pinned).toEqual(new Set(["d", "b", "gone"]));
  expect(ids(items)).toEqual(["a", "b", "c", "d"]);
});

it("只看置顶叠加搜索、类型和状态，按名称自然排序", () => {
  const pinned = new Set(["b", "c", "d"]);
  const films = filterItems(items, "星河", "电影", "订阅中");
  expect(ids(orderSubscriptions(films, pinned, true, "作品名称"))).toEqual(["c", "b"]);
  expect(ids(orderSubscriptions(items, pinned, true, "作品名称"))).toEqual(["d", "c", "b"]);
  expect(orderSubscriptions(items, new Set(["gone"]), true, "默认排序")).toEqual([]);
});

it("分组内按更新时间排序，同一时间稳定排序，缺少日期始终排在组尾", () => {
  const pinned = new Set(["a", "d"]);
  expect(ids(orderSubscriptions(items, pinned, false, "最近更新"))).toEqual(["d", "a", "b", "c"]);
  expect(ids(orderSubscriptions(items, pinned, false, "最久未更新"))).toEqual(["d", "a", "c", "b"]);
  expect(ids(orderSubscriptions(items, new Set(), false, "最久未更新"))).toEqual([
    "c",
    "d",
    "b",
    "a",
  ]);
  expect(ids(orderSubscriptions(items, new Set(), false, "最近更新"))).toEqual([
    "b",
    "c",
    "d",
    "a",
  ]);
});

it("本地只保存置顶 ID，取消最后一项后删除存储键", () => {
  const storage = new Map<string, string>();
  vi.stubGlobal("localStorage", {
    getItem: (key: string) => storage.get(key),
    setItem: (key: string, value: string) => storage.set(key, value),
    removeItem: (key: string) => storage.delete(key),
  });
  expect(readPins()).toEqual(new Set());
  expect(writePins(togglePinnedId(items, new Set(), "d"))).toBe(true);
  expect(storage.get(pinsKey)).toBe('["d"]');
  expect(readPins()).toEqual(new Set(["d"]));
  expect(writePins(togglePinnedId(items, readPins(), "d"))).toBe(true);
  expect(storage.size).toBe(0);
  for (const value of ["[", "null", "{}", "123"]) {
    storage.set(pinsKey, value);
    expect(readPins()).toEqual(new Set());
  }
  storage.set(pinsKey, '["a", 1, "a", null, "", " ", {"作品名称":"夜航"}]');
  expect(readPins()).toEqual(new Set(["a"]));
});

it("浏览器禁止读写时仍可查看并临时置顶", () => {
  const denied = () => {
    throw new Error("storage denied");
  };
  vi.stubGlobal("localStorage", { getItem: denied, setItem: denied, removeItem: denied });
  const pinned = togglePinnedId(items, readPins(), "b");
  expect(writePins(pinned)).toBe(false);
  expect(writePins(new Set())).toBe(false);
  expect(orderSubscriptions(items, pinned, true, "默认排序")).toEqual([items[1]]);
});
