import { expect, it } from "vitest";
import type { Item, Job } from "../../../../../src/features/subscriptions/model";
import { downloadRows } from "../../../../../src/features/tasks/downloads/model";
import type { Download } from "../../../../../src/features/tasks/downloads/model";
import {
  defaults,
  downloadView,
  filterChoices,
} from "../../../../../src/features/tasks/downloads/filters/model";
import type { Filters } from "../../../../../src/features/tasks/downloads/filters/model";

const movie: Item = {
  id: "movie",
  kind: "movie",
  typeName: "电影",
  title: "春分",
  image: "",
  status: "订阅中",
  progress: "",
  updated: 0,
  enabled: true,
};
const active: Job = {
  tag: "active",
  state: "downloading",
  title: "沿途",
  at: 100,
  progress: 0.25,
  speed: 500,
};
const failure = {
  ...active,
  tag: "result-failure",
  state: "下载失败，保留原版",
  downloader: "迅雷",
  transferDetail: "拒绝任务",
  monthly: true,
  version: { title: "BDRemux" },
};

function ids(rows: Download[], changes: Partial<Filters>) {
  return downloadView(rows, { ...defaults, ...changes }).selected.map((row) => row.id);
}

it("搜索和来源、下载器共同限定分组及状态计数，未标明月检的任务不推断为手动检查", () => {
  const rows = downloadRows({
    items: [movie],
    jobs: { running: active },
    upgrades: [
      failure,
      { ...failure, tag: "result-manual", monthly: false },
      { ...failure, tag: "result-legacy", monthly: undefined },
      { ...failure, tag: "result-qb", downloader: "qBittorrent" },
    ],
  });
  expect(downloadView(rows, defaults).selected).toEqual(rows);
  expect(ids(rows, { source: "订阅下载" })).toEqual(["running", "movie"]);
  expect(ids(rows, { type: "movie" })).toEqual(["movie"]);
  expect(ids(rows, { downloader: "未标明" })).toEqual(["running", "movie"]);
  expect(ids(rows, { source: "画质升级" })).toHaveLength(4);
  expect(ids(rows, { source: "非月检" })).toEqual(["result-manual"]);
  expect(ids(rows, { source: "来源未标明" })).toEqual(["result-legacy"]);
  expect(ids(rows, { search: "ＢＤ-remux" })).toHaveLength(4);
  expect(ids(rows, { search: "下载中" })).toEqual(["running"]);
  const view = downloadView(rows, {
    ...defaults,
    search: "拒绝任务",
    group: "历史失败",
    status: "历史 · 下载失败",
    source: "月检",
    downloader: "迅雷",
  });
  expect(view.groupOptions.map((entry) => entry.count)).toEqual([1, 0, 0, 0, 0, 1]);
  expect(view.statusOptions.at(-1)?.label).toBe("历史 · 下载失败 1");
  expect(view.selected.map((row) => row.id)).toEqual([failure.tag]);
});

it("筛选值按快照去重，刷新后保留选中的零匹配来源和下载器", () => {
  const rows = downloadRows({
    items: [movie],
    jobs: {},
    upgrades: [failure, { ...failure, tag: "result-other" }],
  });
  const options = filterChoices(rows, defaults);
  expect(options.typeOptions).toContainEqual({ value: "movie", label: "订阅 · 电影" });
  expect(options.downloaderOptions.filter((item) => item.value === "迅雷")).toHaveLength(1);
  const refreshed = filterChoices([], { ...defaults, type: "movie", downloader: "迅雷" });
  expect(refreshed.typeOptions).toContainEqual({ value: "movie", label: "订阅 · 电影" });
  expect(refreshed.downloaderOptions).toContainEqual({ value: "迅雷", label: "迅雷" });
});

it("仅搜索可见内容，排除路径、内部编号和私密任务的细节", () => {
  const item: Item = { ...movie, kind: "av", title: "DEMO-249", hint: "DEMO-249 无资源" };
  const job = {
    ...active,
    title: item.title,
    key: item.id,
    error: item.title,
    previousTransfer: item.title,
  };
  const rows = [
    ...downloadRows({ items: [item], jobs: {} }),
    ...downloadRows({ items: [item], jobs: { job } }),
    ...downloadRows({
      items: [],
      jobs: {
        "DEMO-249": { ...active, path: "/DEMO-249", tag: "DEMO-249" },
        orphan: { ...active, title: "私密视频", error: item.title },
      },
      upgrades: [{ ...failure, title: "私密视频", version: { title: item.title } }],
    }),
  ];
  expect(ids(rows, { search: "私密视频" })).toHaveLength(4);
  expect(ids(rows, { search: "demo249" })).toEqual([]);
  expect(rows.every((row) => row.detail === undefined)).toBe(true);
});

it("按本地日历含首尾日，升级用结果时间，零时间与缺失时间留在区间外", () => {
  const start = new Date(2026, 2, 8).getTime() / 1000;
  const next = new Date(2026, 2, 9).getTime() / 1000;
  const rows = downloadRows({
    items: [movie],
    jobs: {
      prior: { ...active, at: start - 1 },
      first: { ...active, at: start },
      following: { ...active, at: next },
    },
    upgrades: [
      { ...failure, submittedAt: start - 100, at: next - 1 },
      { ...failure, state: "排队检查", failed: false, tag: "queued", at: 0 },
    ],
  });
  const day = "2026-03-08";
  expect(ids(rows, { from: day, until: day })).toEqual(["first", failure.tag]);
  expect(ids(rows, { until: day })).toEqual(["first", "prior", failure.tag]);
  expect(ids(rows, { from: day })).toEqual(["following", "first", failure.tag]);
  const invalid = downloadView(rows, { ...defaults, from: "2026-03-09", until: day });
  expect(invalid.invalidRange).toBe(true);
  expect(invalid.selected).toEqual([]);
});

it("时间排序跨分组，无时间排后；速度和进度排序只比较还在展示的传输数据", () => {
  const rows = downloadRows({
    items: [movie],
    jobs: {
      fast: active,
      slow: { ...active, at: 200, speed: 100, progress: 0.8 },
      verify: { ...active, at: 300, progress: 1, speed: 99999 },
      ended: { ...active, at: 400, state: "完成", speed: 99999, progress: 1 },
    },
    upgrades: [{ ...failure, at: 500, progress: 1, speed: 99999 }],
  });
  const original = rows.map((row) => row.id);
  expect(ids(rows, { order: "oldest" })).toEqual([
    "fast",
    "slow",
    "verify",
    "ended",
    failure.tag,
    "movie",
  ]);
  expect(ids(rows, { order: "newest" })).toEqual([
    failure.tag,
    "ended",
    "verify",
    "slow",
    "fast",
    "movie",
  ]);
  expect(ids(rows, { order: "speed" })).toEqual([
    "fast",
    "slow",
    "verify",
    "movie",
    "ended",
    failure.tag,
  ]);
  expect(ids(rows, { order: "progress" })).toEqual([
    "verify",
    "slow",
    "fast",
    "movie",
    "ended",
    failure.tag,
  ]);
  expect(ids(rows, { order: "remaining" })).toEqual([
    "fast",
    "slow",
    "verify",
    "movie",
    "ended",
    failure.tag,
  ]);
  expect(rows.map((row) => row.id)).toEqual(original);
});
