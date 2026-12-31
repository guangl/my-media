import { expect, test } from "vitest";
import {
  queueSummary,
  subscriptionSummary,
} from "../../../../src/features/overview/attention/model";

const show = {
  kind: "anime",
  title: "示例",
  image: "",
  typeName: "番剧",
  status: "待补齐",
  progress: "3 / 4 集",
  updated: 1,
  enabled: true,
} as const;

test("counts works separately from ongoing, unsubmitted, current and historical download rows", () => {
  const job = { title: "示例", at: 1, progress: 0, version: { title: "1080p" } };
  const result = subscriptionSummary({
    live: true,
    preview: false,
    downloader: { connected: false },
    items: [
      { ...show, id: "one" },
      { ...show, id: "two", status: "异常" },
      { ...show, id: "three", enabled: false, status: "暂停" },
    ],
    jobs: {
      a: { ...job, key: "two", tag: "a", state: "error" },
      b: { ...job, tag: "b", state: "downloading" },
    },
    upgrades: [
      { ...job, tag: "result-1", movieId: "m", state: "失败", failed: true },
      { ...job, tag: "result-2", movieId: "m", state: "已升级", failed: false, at: 2 },
    ],
  });
  expect(result.attention).toBe(2);
  expect(result.schedule).toBe("自动调度中");
  expect(result.downloader).toBe("下载器离线");
  expect(Object.fromEntries(result.downloads.map(({ group, count }) => [group, count]))).toEqual({
    进行中: 1,
    异常: 1,
    未提交: 1,
    历史失败: 1,
  });
});

test("identifies paused, preview and unconfigured subscription services", () => {
  const empty = { live: false, preview: false, items: [], jobs: {} };
  expect(subscriptionSummary(empty)).toMatchObject({
    schedule: "调度已暂停",
    downloader: "未配置下载器",
    attention: 0,
  });
  expect(
    subscriptionSummary({ ...empty, live: true, preview: true, downloader: { connected: true } }),
  ).toMatchObject({
    schedule: "仅模拟",
    downloader: "下载器在线",
  });
});

test("uses a single full count per attention bucket with a loaded-row fallback", () => {
  const result = queueSummary([
    { kind: "metadata", status: "failed", available: 187 },
    { kind: "metadata", status: "stopped", available: 187 },
    { kind: "subtitle", status: "cancelled", available: 4 },
    { kind: "file", status: "interrupted" },
    { kind: "file", status: "failed" },
    { kind: "file", status: "completed" },
  ]);
  expect(Object.fromEntries(result.map(({ kind, count }) => [kind, count]))).toEqual({
    metadata: 187,
    subtitle: 0,
    segment: 0,
    file: 2,
    deep: 0,
  });
});
