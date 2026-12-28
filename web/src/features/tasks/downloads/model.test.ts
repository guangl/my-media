import { expect, it } from "vitest";
import type { Item, Job } from "../../subscriptions/model";
import { downloadFilters, downloadRows, transferProgress } from "./model";

const film: Item = {
  id: "movie",
  kind: "movie",
  typeName: "电影",
  title: "超辉夜姬！ (2026)",
  status: "订阅中",
  hint: "尚未找到符合条件的资源。",
  progress: "等待入库",
  image: "",
  updated: 0,
  enabled: true,
};
const job: Job = {
  key: film.id,
  tag: "tag",
  title: "片源",
  state: "downloading",
  at: 10,
  progress: 0.3,
};

it("电影未匹配时解释原因，已暂停、已完成和正常追更的番剧不占下载队列", () => {
  const items: Item[] = [
    film,
    { ...film, id: "old", status: "已完成" },
    { ...film, id: "paused", status: "已暂停" },
    { ...film, id: "anime", kind: "anime" },
  ];
  const rows = downloadRows({ items, jobs: {} });
  expect(rows).toHaveLength(1);
  expect(rows[0]).toMatchObject({ group: "未提交", detail: film.hint, action: "refresh" });
  expect(rows[0].job).toBeUndefined();
});

it("多个分集分别显示，旧任务不能遮住新的缺集", () => {
  const items: Item[] = [
    { ...film, kind: "series", title: "星空 · 第 1 季", status: "待补齐", hint: "缺少第 2 集" },
  ];
  const old = { ...job, state: "完成", n: 1, readiness: { ready: false, reason: "等待字幕处理" } };
  const rows = downloadRows({ items, jobs: { old } });
  expect(rows.map((r) => r.group)).toEqual(["未提交", "已结束"]);
  expect(rows[1]).toMatchObject({ detail: "等待字幕处理", status: "已交付" });
  const busy = downloadRows({
    items,
    jobs: { old, job: { ...job, n: 2 }, next: { ...job, n: 3, at: 15 } },
  });
  expect(busy.map((r) => r.title)).toEqual(
    [3, 2, 1].map((n) => "星空 · 第 1 季 · 第 " + n + " 集"),
  );
});

it.each([
  [1, 10, "旋风动漫 / Anime Garden", "downloading"],
  [2, 9, "Knaben", "stalledDL"],
] as const)("整季包显示第 %i 季全 %i 集，保留来源和交付集号", (season, total, source, state) => {
  const title = "99.9 · 第 " + season + " 季";
  const item: Item = { ...film, kind: "series", title };
  const pack = { ...job, n: 1, state, title: title + "全 " + total + " 集 · " + source };
  const [row] = downloadRows({ items: [item], jobs: { pack } });
  expect(row.title).toBe(title + " · 全 " + total + " 集");
  expect(row.detail).toBe(source);
  expect(row.job?.n).toBe(1);
});

it("不把其他季的标题或片源描述中的全集字样当成整季任务", () => {
  const item: Item = { ...film, kind: "series", title: "星空 · 第 1 季" };
  for (const title of [
    "星空 · 第 2 季全 9 集",
    "星空 · 第 1 季 · 预告全 9 集",
    "星空 · 第 1 季全 9 集选段",
  ]) {
    const [row] = downloadRows({ items: [item], jobs: { one: { ...job, n: 1, title } } });
    expect(row.title).toBe("星空 · 第 1 季 · 第 1 集");
    expect(row.detail).toBe(title);
  }
});

it.each([
  ["stalledDL", "下载停滞", "stop"],
  ["stoppedDL", "已暂停", "startTask"],
  ["pausedDL", "已暂停", "startTask"],
  ["异常", "下载异常", "retry"],
  ["checkingDL", "校验中", undefined],
  ["stoppedUP", "等待入库", undefined],
  ["取消", "已取消", undefined],
])("对应下载器状态 %s 和可用操作", (state, status, action) => {
  const [row] = downloadRows({ items: [], jobs: { job: { ...job, state: state! } } });
  expect(row.status).toBe(status);
  expect(row.action).toBe(action);
});

it("完成传输与交付分开，未完成时显示速度并避免四舍五入到 100%", () => {
  const full = { ...job, progress: 1, speed: 2048 };
  expect(transferProgress({ ...full, progress: 0.99999 })?.label).toBe("99.9% · 2 KiB/s");
  expect(transferProgress(full)?.label).toBe("100.0%");
  expect(transferProgress({ ...job, progress: 0.00008, speed: 166 })?.label).toBe(
    "<0.1% · 166 B/s",
  );
  expect(transferProgress({ ...job, speed: 1024 })?.label).toBe("30.0% · 1 KiB/s");
  expect(transferProgress({ ...job, speed: 0 })?.label).toBe("30.0%");
  expect(downloadRows({ items: [film], jobs: { full } })[0].status).toBe("确认中");
  expect(transferProgress({ ...job, progress: NaN })).toBeUndefined();
});

it("私密订阅在等待和下载时都使用通用标题", () => {
  const items: Item[] = [{ ...film, kind: "av", title: "DEMO-123" }];
  expect(downloadRows({ items, jobs: {} })[0].title).toBe("私密视频");
  const [row] = downloadRows({ items, jobs: { job } });
  expect(row.title).toBe("私密视频");
  expect(row.detail).toBeUndefined();
});

it("筛选直接使用徽标，取消和交付分别计数，刷新保留当前筛选", () => {
  const rows = downloadRows({
    items: [{ ...film, kind: "series", status: "待补齐" }],
    jobs: { a: { ...job, key: "a" }, b: { ...job, state: "取消" }, c: { ...job, state: "完成" } },
  });
  expect(downloadFilters(rows, "排队中").map((option) => option.label)).toEqual([
    "全部 4",
    "下载中 1",
    "待补齐 1",
    "已取消 1",
    "已交付 1",
    "排队中 0",
  ]);
});
