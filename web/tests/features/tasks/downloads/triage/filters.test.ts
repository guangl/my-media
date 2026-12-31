import { expect, it } from "vitest";
import type { Job } from "../../../../../src/features/subscriptions/model";
import { downloadRows } from "../../../../../src/features/tasks/downloads/model";
import { defaults, downloadView } from "../../../../../src/features/tasks/downloads/filters/model";

function failure(id: string, state: string, extra: Partial<Job> = {}) {
  return {
    tag: "result-" + id,
    at: 1,
    title: "夜航",
    movieId: "film",
    version: { title: "BDRemux" },
    state,
    progress: 0,
    failed: true,
    ...extra,
  };
}

const history = { ...defaults, group: "历史失败" } as const;
const rows = downloadRows({
  items: [],
  jobs: { regular: { tag: "regular", at: 2, title: "曙光", state: "stalledDL", progress: 0.1 } },
  upgrades: [
    failure("a", "下载失败，保留原版", {
      monthly: true,
      downloader: "迅雷",
      transferDetail: "迅雷 · 根据版权方要求，无法帮您下载",
    }),
    failure("b", "下载失败，qBittorrent 拒绝任务", { monthly: false, downloader: "qBittorrent" }),
    failure("c", "下载失败，保留原版", {
      previousTransfer: "迅雷拒绝任务",
      laterState: "下载停滞",
    }),
    failure("d", "下载停滞，已暂停该版本", { monthly: true, at: 4 }),
    failure("e", "下载失败，保留原版", { tag: "upgrade-e", at: 5 }),
  ],
});

it("按每次历史失败计数，排除进行中、当前异常及旧下载原因，按记录数排序并保留同名作品", () => {
  const view = downloadView(rows, { ...history, reason: "下载器拒绝" });
  expect(view.reasonOptions.map(({ label }) => label)).toEqual([
    "全部原因 4",
    "下载停滞 1",
    "版权限制 1",
    "下载器拒绝 1",
    "下载失败 1",
  ]);
  expect(view.selected.map((row) => row.id)).toEqual(["result-b"]);
  const mixed = downloadView(rows, defaults);
  expect(mixed.reasonOptions[0].label).toBe("全部原因 5");
  expect(mixed.selected).toEqual(rows);
  expect(downloadView(rows, { ...history, reason: "下载失败" }).selected[0].id).toBe("result-c");
});

it("按来源、类型、下载器和状态逐步缩小范围，保留过滤后的独立分组计数", () => {
  const monthly = downloadView(rows, {
    ...history,
    type: "upgrades" as const,
    source: "月检",
    status: "历史 · 下载失败",
  });
  expect(monthly.groupOptions[0].count).toBe(2);
  expect(monthly.reasonOptions.map(({ label }) => label)).toEqual(["全部原因 1", "版权限制 1"]);
  expect(monthly.selected.map((row) => row.id)).toEqual(["result-a"]);
  expect(
    downloadView(rows, { ...history, downloader: "qBittorrent", source: "非月检" }).selected.map(
      (row) => row.id,
    ),
  ).toEqual(["result-b"]);
  expect(
    downloadView(rows, {
      ...history,
      downloader: "未标明",
      source: "来源未标明",
    }).selected.map((row) => row.id),
  ).toEqual(["result-c"]);
  expect(
    downloadView(rows, { ...defaults, source: "订阅下载" }).selected.map((row) => row.id),
  ).toEqual(["regular"]);
});

it("来源和原因不明时不从版本名、标题和后续结果推断", () => {
  const unknown = downloadRows({
    items: [],
    jobs: {},
    upgrades: [
      {
        ...failure("unknown", "异常", { title: "下载超时", laterState: "核验未通过" }),
        version: { title: "月检 · 下载失败，迅雷拒绝任务" },
      },
    ],
  });
  const view = downloadView(unknown, { ...history, source: "来源未标明" });
  expect(view.reasonOptions.at(-1)?.label).toBe("其他或未说明 1");
  expect(downloadView(unknown, { ...history, source: "月检" }).selected).toEqual([]);
});

it.each([
  ["下载超时，24 小时进度不足 95%", "下载超时"],
  ["文件已变动，请等待媒体库重新扫描后再试", "文件变动或不可用"],
  ["原文件已变动，停止换源", "文件变动或不可用"],
  ["文件不可用", "文件变动或不可用"],
  ["请先匹配作品资料，并确认文件已入库、可播放", "资料或入库待核对"],
  ["资源检查失败", "资源检查失败"],
  ["核验未通过，保留原版（时长差异过大）", "核验未通过"],
  ["下载失败，保留原版", "下载文件缺失"],
])("识别当次状态 %s", (state, reason) => {
  const sample = downloadRows({
    items: [],
    jobs: {},
    upgrades: [
      failure("a", state, { transferDetail: "qBittorrent · 下载文件缺失（missingFiles）" }),
    ],
  });
  expect(downloadView(sample, history).reasonOptions.at(-1)?.label).toBe(reason + " 1");
});

it("刷新或搜索无结果时保留选中条件，匹配数保持为零", () => {
  const filters = {
    ...history,
    type: "upgrades" as const,
    source: "月检",
    downloader: "迅雷",
    reason: "版权限制",
  };
  const empty = downloadView([], filters);
  expect(empty.selected).toEqual([]);
  expect(empty.typeOptions.at(-1)?.value).toBe(filters.type);
  expect(empty.sourceOptions.some((entry) => entry.value === filters.source)).toBe(true);
  expect(empty.downloaderOptions.at(-1)?.value).toBe(filters.downloader);
  expect(empty.reasonOptions.at(-1)?.label).toBe("版权限制 0");
  const mismatch = downloadView(rows, { ...filters, search: "下载停滞" });
  expect(mismatch.reasonOptions.at(-1)?.label).toBe("版权限制 0");
  expect(downloadView(rows, filters).selected).toHaveLength(1);
});

it.each([
  ["夜 航", 4],
  ["版权方要求", 1],
  ["ＱＢｉｔＴｏｒｒｅｎｔ", 1],
  ["bd-remux", 4],
  ["历史 · 下载停滞", 1],
  ["画质升级", 4],
])("在展示字段中规范化搜索 %s", (search, count) => {
  expect(downloadView(rows, { ...history, search }).selected).toHaveLength(count);
});

it("不搜索私密作品的原始标题、路径和内部标记", () => {
  const privateRows = downloadRows({
    items: [
      {
        id: "item",
        kind: "av",
        title: "Hidden",
        typeName: "番号",
        image: "",
        status: "订阅中",
        progress: "",
        enabled: true,
        updated: 0,
      },
    ],
    jobs: {
      task: {
        tag: "secret",
        key: "item",
        at: 1,
        title: "Hidden",
        path: "/private/hidden",
        state: "downloading",
        progress: 0,
      },
    },
  });
  for (const search of ["hidden", "secret", "private"]) {
    expect(downloadView(privateRows, { ...defaults, search }).selected).toEqual([]);
  }
  expect(downloadView(privateRows, { ...defaults, search: "私密视频" }).selected).toHaveLength(1);
});
