import { expect, it } from "vitest";
import { airSchedule } from "../../../../src/features/subscriptions/model";
import type { Item, Show } from "../../../../src/features/subscriptions/model";
import {
  followedAnime,
  weeklySchedule,
} from "../../../../src/features/subscriptions/weekly/schedule";

function subscription(id: string): Item {
  return {
    id,
    title: "同名番剧",
    image: "",
    kind: "anime",
    typeName: "番剧",
    status: "订阅中",
    updated: 0,
    enabled: true,
    progress: "3 / 12 集",
  };
}
function show(bgm: number, day = 1, airTime?: string): Show {
  return { kind: "anime", title: "放送名", bgm, day, airTime, enabled: true };
}

const days = airSchedule(Date.parse("2026-12-26T16:00:00Z")).days;

it("只展示订阅和清单都启用的番剧，保留待补齐或档期未知的项目，不推断完结", () => {
  const items: Item[] = [
    { ...subscription("film"), kind: "movie" },
    { ...subscription("paused"), enabled: false, status: "下载中" },
    { ...subscription("finished"), status: "已完成" },
    subscription("disabled"),
    subscription("mixed"),
    { ...subscription("gaps"), status: "待补齐" },
    { ...subscription("full"), progress: "12 / 12 集" },
    subscription("missing"),
  ];
  expect(
    followedAnime(items, {
      disabled: { ...show(1), enabled: false },
      mixed: { ...show(1), kind: "series" },
      gaps: show(3),
      full: show(4),
    }).map((item) => item.id),
  ).toEqual(["gaps", "full", "missing"]);
});

it("按北京时间从周日跨年滚动七天，只按本周榜单编号排期，准确保留各自进度", () => {
  const items = ["sunday", "saturday", "unlisted"].map(subscription);
  const shows = { sunday: show(1), saturday: show(2), unlisted: show(3) };
  const calendar = [
    show(2, 6, "00:00"),
    show(1, 7, "23:59"),
    { ...show(4, 1), title: "同名番剧" },
    { ...show(3, 4), kind: "movie" as const },
  ];
  expect(weeklySchedule(items, shows, calendar, days)).toEqual([
    {
      date: "2026-12-27",
      label: "今天 · 周日 12/27",
      entries: [{ item: items[0], time: "23:59" }],
    },
    { date: "2027-01-02", label: "周六 01/02", entries: [{ item: items[1], time: "00:00" }] },
    { label: "档期待确认", entries: [{ item: items[2] }] },
  ]);
});

it("同日按时刻稳定排序，未知或无效时间仍保留星期，重复记录只显示一次", () => {
  const items = ["a", "b", "c", "d", "e"].map(subscription);
  const shows = { a: show(1), b: show(2), c: show(3), d: show(4), e: show(5) };
  const calendar = [
    show(1, 1, "24:00"),
    show(2, 1, "13:20"),
    show(3, 1),
    show(4, 1, "00:13"),
    show(5, 1, "11:60"),
    show(4, 1, "00:13"),
  ];
  const [day] = weeklySchedule(items, shows, calendar, days);
  expect(day.entries.map(({ item, time }) => [item.id, time])).toEqual([
    ["d", "00:13"],
    ["b", "13:20"],
    ["a", undefined],
    ["c", undefined],
    ["e", undefined],
  ]);
  expect(items.map((item) => item.id)).toEqual(["a", "b", "c", "d", "e"]);
});

it("不把无效编号、冲突档期、早于首播日的场次和缺失的榜单当作本周放送", () => {
  const items = ["a", "b", "c", "d", "e", "f", "g"].map(subscription);
  const shows = {
    a: show(0),
    b: show(2),
    c: show(3),
    d: show(4),
    e: show(5),
    g: { ...show(7), releaseDate: "2027-01-05" },
  };
  const calendar = [
    show(0),
    show(2, 0),
    show(3, 1),
    show(3, 2),
    { ...show(4), date: "2027-01-04" },
    { ...show(5), upcoming: true },
    show(7),
  ];
  for (const rows of [calendar, []]) {
    expect(weeklySchedule(items, shows, rows, days)).toEqual([
      { label: "档期待确认", entries: items.map((item) => ({ item })) },
    ]);
  }
});
