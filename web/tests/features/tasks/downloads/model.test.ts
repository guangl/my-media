import { defaults, downloadView } from "../../../../src/features/tasks/downloads/filters/model";
import { expect, it } from "vitest";
import type { Item, Job } from "../../../../src/features/subscriptions/model";
import type { DownloadOrder } from "../../../../src/features/tasks/downloads/model";
import {
  downloadFilters,
  downloadRows,
  downloadTimes,
  downloadTypes,
  progressJob,
  scanProgress,
  transferProgress,
  transferSummary,
} from "../../../../src/features/tasks/downloads/model";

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

it("独立升级任务沿用下载列表，保留结果但禁止误用普通下载控制", () => {
  const upgrade = {
    ...job,
    tag: "upgrade-1",
    movieId: "m",
    state: "核验中",
    version: { title: "BDRemux" },
  };
  const rows = downloadRows({
    items: [],
    jobs: {},
    upgrades: [upgrade, { ...upgrade, tag: "result-m", state: "已升级" }],
  });
  expect(rows.map((row) => row.group)).toEqual(["进行中", "已结束"]);
  expect(rows[0]).toMatchObject({ type: "画质升级", detail: "BDRemux" });
  expect(rows[0].action).toBeUndefined();
});

it("同类核验失败共用筛选项，保留各自的处理结果、原因和版本", () => {
  const reasons = ["时长差异过大或分辨率降低", "已单独核验第 1 集，新版比原版短 110 秒"];
  const upgrades = reasons.map((reason, index) => ({
    ...job,
    tag: "result-" + index,
    state: "核验未通过，保留原版（" + reason + "）",
    version: { title: "BDRemux" },
  }));
  const rows = downloadRows({ items: [], jobs: {}, upgrades });
  expect(downloadFilters(rows, "历史失败", "").statusOptions.map((option) => option.label)).toEqual(
    ["全部状态", "历史 · 核验未通过 2"],
  );
  expect(rows.map((row) => row.detail)).toEqual(
    reasons.map((reason) => "保留原版（" + reason + "） · BDRemux"),
  );
  expect(rows.every((row) => row.group === "历史失败")).toBe(true);
});

it("月检已检查数包含待升级，未找到更好版本的作品单独计数", () => {
  const scan = {
    month: "2026-12",
    checked: 525,
    total: 5207,
    upgraded: 1,
    failed: 262,
    pending: 12,
  };
  expect(scanProgress(scan)).toMatchObject({ unchanged: 250, label: "10.0%" });
  expect(scanProgress({ ...scan, checked: 526, pending: 13 }).unchanged).toBe(250);
});

it("月检的最后一项完成前不显示百分之百", () => {
  const scan = { month: "2027-01", checked: 5206, total: 5207, upgraded: 3, failed: 1, pending: 2 };
  expect(scanProgress(scan).label).toContain("99.9%");
  expect(scanProgress({ ...scan, checked: 1 }).value).toBeGreaterThan(0);
  expect(scanProgress({ ...scan, checked: 1 }).label).toContain("<0.1%");
  expect(scanProgress({ ...scan, checked: 5207 }).value).toBe(100);
});

it("任务分组固定，组内按徽标筛选，取消和交付分别计数", () => {
  const rows = downloadRows({
    items: [{ ...film, kind: "series", status: "待补齐" }],
    jobs: { a: { ...job, key: "a" }, b: { ...job, state: "取消" }, c: { ...job, state: "完成" } },
  });
  const { groupOptions, statusOptions, selected } = downloadFilters(rows, "已结束", "已交付");
  expect(groupOptions.map((option) => option.label)).toEqual([
    "全部 4",
    "进行中 1",
    "异常 0",
    "未提交 1",
    "已结束 2",
    "历史失败 0",
  ]);
  expect(statusOptions.map((option) => option.label)).toEqual(["全部状态", "已取消 1", "已交付 1"]);
  expect(selected.map((row) => row.id)).toEqual(["c"]);
  expect(downloadFilters(rows, "已结束", "").selected).toHaveLength(2);
});

it("当前停滞与历史停滞独立计数，刷新至零条时仍保留筛选", () => {
  const rows = downloadRows({
    items: [],
    jobs: { stalled: { ...job, state: "stalledDL" } },
    upgrades: [
      { ...job, tag: "result-a", state: "下载停滞，已暂停该版本", version: { title: "4K" } },
    ],
  });
  const all = downloadFilters(rows, "全部", "下载停滞");
  expect(all.statusOptions.at(-1)?.label).toBe("历史 · 下载停滞 1");
  expect(all.selected).toHaveLength(1);
  expect(
    downloadFilters(rows, "历史失败", "历史 · 下载停滞").selected.map((row) => row.id),
  ).toEqual(["result-a"]);
  const refreshed = downloadFilters(rows.slice(0, 1), "历史失败", "历史 · 下载停滞");
  expect(refreshed.statusOptions.at(-1)?.label).toBe("历史 · 下载停滞 0");
  expect(refreshed.selected).toEqual([]);
});

it("画质升级区分提交、停止和结束时间，旧记录只显示结束时间", () => {
  const result = {
    ...job,
    tag: "result-a",
    at: 30,
    state: "下载停滞，已暂停该版本",
    version: { title: "4K" },
  };
  expect(downloadTimes(result, String)).toEqual(["30000 结束"]);
  expect(downloadTimes({ ...result, submittedAt: 10, stoppedAt: 20 }, String)).toEqual([
    "10000 提交",
    "20000 停止",
    "30000 结束",
  ]);
  expect(downloadTimes({ ...result, tag: "upgrade-1" }, String)).toEqual(["30000 提交"]);
  const rows = downloadRows({
    items: [],
    jobs: {},
    upgrades: [
      result,
      { ...result, tag: "result-b", state: "文件已变动", failed: true, error: "请重新扫描" },
    ],
  });
  expect(rows.map((row) => row.group)).toEqual(["历史失败", "历史失败"]);
  expect(rows[1].detail).toContain("请重新扫描");
});

it("手动重试和成功不会让月检历史混入当前异常，旧记录可显示后续结果", () => {
  const failure = {
    ...job,
    movieId: "m",
    tag: "result-old",
    state: "下载失败，保留原版",
    failed: true,
    monthly: true,
    transferDetail: "迅雷 · 根据版权方要求，无法帮您下载",
    version: { title: "1080p" },
  };
  for (const [tag, state, expected] of [
    ["queued-m", "排队检查", "当前排队检查"],
    ["result-m", "已升级", "后续已升级"],
  ]) {
    const rows = downloadRows({
      items: [],
      jobs: {},
      upgrades: [
        { ...failure, tag, at: tag.startsWith("queued") ? 0 : 20, state, failed: false },
        failure,
      ],
    });
    expect(rows[1].group).toBe("历史失败");
    expect(rows[1].detail).toContain(expected);
    expect(rows[1].detail).toContain("根据版权方要求，无法帮您下载");
    expect(downloadFilters(rows, "异常", "").selected).toHaveLength(0);
  }
  const rows = downloadRows({
    items: [],
    jobs: { a: { ...job, state: "异常", transferDetail: "下载文件缺失" } },
    upgrades: [
      { ...failure, laterState: "已升级" },
      {
        ...failure,
        movieId: "b",
        state: "下载中",
        tag: "upgrade-2",
        failed: false,
        transferDetail: undefined,
        previousTransfer: "迅雷拒绝任务",
      },
    ],
  });
  expect(rows[0].detail).toContain("上次下载 · 迅雷拒绝任务");
  expect(rows[1].detail).toBe("下载文件缺失");
  expect(rows[2].detail).toContain("后续已升级");
  expect(
    downloadRows({ items: [], jobs: {}, upgrades: [{ ...failure, hasRevision: true }] })[0].detail,
  ).toContain("另有升级记录");
});

it("同一下载器拒绝原因只展示一次", () => {
  const refusal = "qBittorrent 拒绝任务";
  const [row] = downloadRows({
    items: [],
    jobs: {},
    upgrades: [
      {
        ...job,
        tag: "result-refused",
        state: "下载失败，" + refusal,
        transferDetail: refusal,
        error: refusal,
        version: { title: "BDRemux" },
      },
    ],
  });
  expect(row.detail).toBe(refusal + " · BDRemux");
});

it("画质复查区分没有资源和候选不达标，保留结束状态", () => {
  for (const comparison of ["检索源未返回可识别的资源", "匹配 6 个版本，预估码率提升不足"]) {
    const [row] = downloadRows({
      items: [],
      jobs: {},
      upgrades: [
        {
          ...job,
          movieId: film.id,
          tag: "result-film",
          state: "未找到更优版本",
          comparison,
          version: { title: "" },
        },
      ],
    });
    expect(row).toMatchObject({ group: "已结束", detail: comparison });
  }
});

it("按订阅类型筛选时更新分组和状态计数，不从标题推断类型或在选项中暴露作品", () => {
  const rows = downloadRows({
    items: [film, { ...film, id: "private", kind: "av", title: "DEMO-123" }],
    jobs: { unknown: { ...job, key: "gone", title: "电影" } },
    upgrades: [{ ...job, tag: "upgrade", state: "下载中", version: { title: "4K" } }],
  });
  expect(downloadTypes(rows, "all").map(({ label }) => label)).toEqual([
    "全部类型",
    "全部订阅",
    "订阅 · 电影",
    "订阅 · 私密视频",
    "画质升级",
  ]);
  expect(downloadFilters(rows, "全部", "", "subscriptions").selected).toHaveLength(3);
  const { groupOptions, statusOptions, selected } = downloadFilters(rows, "未提交", "", "movie");
  expect(groupOptions.map(({ count }) => count)).toEqual([1, 0, 0, 1, 0, 0]);
  expect(statusOptions.at(-1)?.label).toBe("未提交 1");
  expect(selected.map(({ id }) => id)).toEqual([film.id]);
  expect(downloadFilters(rows, "全部", "", "av").selected[0].title).toBe("私密视频");
  expect(downloadTypes([], "av").map(({ value }) => value)).toEqual(["all", "av"]);
});

it("只把明确标记的升级归入月检或非月检，分组仍可区分历史失败", () => {
  const upgrade = { ...job, state: "下载失败", version: { title: "4K" } };
  const rows = downloadRows({
    items: [],
    jobs: { other: { ...job, monthly: true } },
    upgrades: [
      { ...upgrade, tag: "result-scan", monthly: true },
      { ...upgrade, tag: "result-manual", monthly: false },
      { ...upgrade, tag: "result-legacy" },
      { ...upgrade, tag: "active", state: "下载中" },
    ],
  });
  expect(downloadTypes(rows, "all").map(({ value }) => value)).toEqual([
    "all",
    "subscriptions",
    "upgrades",
  ]);
  expect(downloadFilters(rows, "全部", "", "upgrades").selected).toHaveLength(4);
  expect(downloadView(rows, { ...defaults, source: "月检" }).selected.map(({ id }) => id)).toEqual([
    "result-scan",
  ]);
  expect(
    downloadView(rows, {
      ...defaults,
      group: "历史失败",
      status: "历史 · 下载失败",
      source: "非月检",
    }).selected.map(({ id }) => id),
  ).toEqual(["result-manual"]);
  expect(
    downloadView(rows, { ...defaults, group: "进行中", source: "非月检" }).selected,
  ).toHaveLength(0);
});

it("跨分组合并排序，不修改默认顺序，缺少时间或进度的记录始终排在最后", () => {
  const rows = downloadRows({
    items: [{ ...film, id: "waiting" }],
    jobs: {
      a: { ...job, at: 20, speed: 20, progress: 0.6 },
      b: { ...job, at: 30, speed: 10, progress: 0.2 },
      c: { ...job, at: 10, speed: 20, progress: 0.4 },
      invalid: { ...job, at: 5, speed: 100, progress: NaN },
    },
    upgrades: [
      {
        ...job,
        tag: "result-old",
        at: 40,
        submittedAt: 1,
        state: "已升级",
        progress: 1,
        speed: 40,
        version: { title: "4K" },
      },
      { ...job, tag: "queued-m", at: 0, state: "排队检查", progress: 0, version: { title: "" } },
    ],
  });
  const ids = (order: DownloadOrder) =>
    downloadFilters(rows, "全部", "", "all", order).selected.map(({ id }) => id);
  const tail = ["invalid", "queued-m", "waiting", "result-old"];
  expect(ids("speed")).toEqual(["a", "c", "b", ...tail]);
  expect(ids("progress")).toEqual(["a", "c", "b", ...tail]);
  expect(ids("remaining")).toEqual(["b", "c", "a", ...tail]);
  expect(ids("newest")).toEqual(["result-old", "b", "a", "c", "invalid", "queued-m", "waiting"]);
  expect(ids("oldest")).toEqual(["invalid", "c", "a", "b", "result-old", "queued-m", "waiting"]);
  expect(ids("default")).toEqual(["b", "a", "c", ...tail]);
  expect(progressJob(rows[4])).toBeUndefined();
});

it("汇总整个筛选结果的传输速率，暂停、停滞、核验和历史任务的旧速率不计入", () => {
  const transfer = { ...job, speed: 524288 };
  const rows = downloadRows({
    items: [],
    jobs: {
      active: transfer,
      forced: { ...transfer, state: "forcedDL", speed: 1048576 },
      stalled: { ...transfer, state: "stalledDL" },
      stopped: { ...transfer, state: "stoppedDL" },
      checking: { ...transfer, state: "checkingDL" },
      finished: { ...transfer, progress: 1 },
      delivered: { ...transfer, state: "完成" },
    },
    upgrades: [
      { ...transfer, tag: "upgrade", state: "下载中", version: { title: "4K" } },
      { ...transfer, tag: "result-old", state: "下载停滞，已暂停该版本", version: { title: "4K" } },
    ],
  });
  expect(transferSummary(rows)).toEqual({ downloading: 3, stalled: 1, rate: "2.00 MiB/s" });
  expect(
    transferSummary(downloadFilters(rows, "进行中", "下载中", "subscriptions").selected),
  ).toEqual({
    downloading: 1,
    stalled: 0,
    rate: "512 KiB/s",
  });
  expect(transferSummary(downloadFilters(rows, "历史失败", "").selected)).toEqual({
    downloading: 0,
    stalled: 0,
    rate: "0 B/s",
  });
  expect(transferProgress({ ...transfer, state: "pausedDL" })?.label).toBe("30.0%");
});

it("零速仍按实际状态计数，排除非数字和负速率，统计包含第二页", () => {
  const jobs = Object.fromEntries(
    Array.from({ length: 22 }, (_, n) => [n, { ...job, speed: [NaN, Infinity, -20, 0][n] ?? 2 }]),
  );
  const rows = downloadRows({ items: [], jobs });
  expect(transferSummary(rows)).toEqual({ downloading: 22, stalled: 0, rate: "36 B/s" });
  expect(transferSummary([])).toEqual({ downloading: 0, stalled: 0, rate: "0 B/s" });
});

it("下载器、任务来源、作品和分组可组合筛选，旧记录不推断月检或下载器", () => {
  const upgrade = { ...job, title: "暮色", version: { title: "4K" }, downloader: "迅雷" };
  const rows = downloadRows({
    items: [film],
    jobs: { episode: { ...job, key: "episode", downloader: "迅雷" } },
    upgrades: [
      { ...upgrade, tag: "result-a", monthly: true, state: "下载失败" },
      { ...upgrade, tag: "result-b", monthly: false, state: "下载失败", downloader: "qBittorrent" },
      { ...upgrade, tag: "upgrade-c", state: "核验中", downloader: undefined },
    ],
  });
  const result = downloadView(rows, {
    ...defaults,
    group: "历史失败",
    status: "历史 · 下载失败",
    search: "暮 色",
    downloader: "迅雷",
    source: "月检",
  });
  expect(result.groupOptions[0].count).toBe(1);
  expect(result.selected.map((r) => r.id)).toEqual(["result-a"]);
  expect(downloadView(rows, { ...defaults, source: "画质升级" }).selected).toHaveLength(3);
  expect(downloadView(rows, { ...defaults, source: "非月检" }).selected.map((r) => r.id)).toEqual([
    "result-b",
  ]);
  expect(
    downloadView(rows, { ...defaults, source: "订阅下载", downloader: "未标明" }).selected.map(
      (r) => r.id,
    ),
  ).toEqual([film.id]);
  expect(
    downloadView(rows, { ...defaults, source: "订阅下载", downloader: "迅雷" }).selected.map(
      (r) => r.id,
    ),
  ).toEqual(["episode"]);
  const empty = downloadView([], { ...defaults, downloader: "迅雷", reason: "下载超时" });
  expect(empty.downloaderOptions.at(-1)?.value).toBe("迅雷");
  expect(empty.reasonOptions.slice(1)).toEqual([
    { value: "下载超时", count: 0, label: "下载超时 0" },
  ]);
});

it("每条失败只按本次诊断归类，忽略后续结果、旧下载、标题和进行中任务", () => {
  const upgrade = {
    ...job,
    version: { title: "版权限制" },
    previousTransfer: "下载停滞",
    laterState: "超时",
    failed: true,
  };
  const rows = downloadRows({
    items: [{ ...film, status: "异常", hint: "其他提示" }],
    jobs: {
      missing: { ...job, key: "a", state: "missingFiles" },
      stalled: { ...job, key: "b", state: "stalledDL" },
      disk: {
        ...job,
        key: "c",
        state: "error",
        transferDetail: "qBittorrent · No space left on device",
      },
    },
    upgrades: [
      {
        ...upgrade,
        tag: "result-a",
        state: "下载失败",
        transferDetail: "迅雷 · 根据版权方要求，无法帮您下载",
      },
      { ...upgrade, tag: "result-b", state: "核验未通过，保留原版" },
      { ...upgrade, tag: "result-c", state: "核验未通过，时长不符" },
      { ...upgrade, tag: "result-d", state: "未找到更优版本", failed: false },
    ],
  });
  const result = downloadView(rows, { ...defaults, reason: "核验未通过" });
  expect(result.selected.map((r) => r.id)).toEqual(["result-b", "result-c"]);
  expect(Object.fromEntries(result.reasonOptions.slice(1).map((r) => [r.value, r.count]))).toEqual({
    下载文件缺失: 1,
    空间不足: 1,
    版权限制: 1,
    核验未通过: 2,
    其他或未说明: 1,
  });
  expect(
    downloadView(rows, {
      ...defaults,
      group: "历史失败",
      status: "历史 · 下载失败",
    }).reasonOptions.slice(1),
  ).toEqual([{ value: "版权限制", count: 1, label: "版权限制 1" }]);
});
