import { downloadStatus, labels as mediaLabels } from "../../subscriptions/model";
import type { Item, Job, Kind, Snapshot } from "../../subscriptions/model";

export const groups = ["进行中", "异常", "未提交", "已结束", "历史失败"] as const;
type Group = (typeof groups)[number];
export type DownloadGroup = "全部" | Group;
export const actions = {
  refresh: "检查资源",
  stop: "暂停",
  startTask: "继续",
  retry: "重试",
};

export type Download = {
  id: string;
  title: string;
  type: string;
  source: Kind | "subscriptions" | "upgrades";
  detail?: string;
  group: Group;
  status: string;
  job?: Job;
  action?: keyof typeof actions;
};

const privateTitle = "私密视频";
const labels = new Map([
  ["downloading", "下载中"],
  ["forcedDL", "强制下载中"],
  ["metaDL", "获取种子信息"],
  ["forcedMetaDL", "获取种子信息"],
  ["queuedDL", "排队中"],
  ["stalledDL", "下载停滞"],
]);

function transfer(job: Job): Pick<Download, "group" | "status" | "action"> {
  const { state, progress } = job;
  if (state === "完成" || state === "取消")
    return { group: "已结束", status: state === "完成" ? "已交付" : "已取消" };
  if (["异常", "error", "missingFiles"].includes(state))
    return {
      group: "异常",
      status: state === "missingFiles" ? "文件缺失" : "下载异常",
      action: "retry",
    };
  const stage = downloadStatus(job);
  if (stage !== "确认中" || progress >= 1) return { group: "进行中", status: stage };
  if (state === "pausedDL" || state === "stoppedDL")
    return { group: "进行中", status: "已暂停", action: "startTask" };
  const label = labels.get(state);
  return label
    ? { group: "进行中", status: label, action: "stop" }
    : { group: "进行中", status: state };
}

function waiting(item: Item): Download {
  const failed = item.status === "异常";
  const pending = item.status === "订阅中" && (item.kind === "movie" || item.kind === "av");
  return {
    id: item.id,
    title: item.kind === "av" ? privateTitle : item.title,
    type: item.typeName,
    source: item.kind,
    group: failed ? "异常" : "未提交",
    status: pending ? "未提交" : item.status,
    detail:
      item.kind === "av"
        ? undefined
        : item.status === "待发行"
          ? item.progress
          : item.hint || "尚未提交下载任务。",
    action:
      item.id && item.enabled && item.status !== "待发行" && item.status !== "补齐排队中"
        ? "refresh"
        : undefined,
  };
}

function releaseLabel(item: Item | undefined, job: Job) {
  if (item?.kind === "av") return { title: privateTitle, release: undefined };
  const title = item?.title || job.title;
  const release = title !== job.title ? job.title : undefined;
  if (item?.kind !== "series") return { title, release };

  // A season pack uses episode 1 for delivery. Its public title carries
  // the verified count directly after the exact subscription title.
  if (job.n === 1 && release?.startsWith(title)) {
    const pack = /^全 ([1-9]\d{0,2}) 集(?: · (.+))?$/.exec(release.slice(title.length));
    if (pack && Number(pack[1]) > 1) {
      return { title: title + " · 全 " + pack[1] + " 集", release: pack[2] };
    }
  }
  return { title: job.n ? title + " · 第 " + job.n + " 集" : title, release };
}

export function downloadTimes(job: Job, format: (at: number) => string) {
  const result = job.tag.startsWith("result-");
  const entries = [
    [result ? job.submittedAt : job.at, "提交"],
    [job.stoppedAt, "停止"],
    [result ? job.at : undefined, "结束"],
  ] as const;
  return entries.flatMap(([at, label]) => (at ? [format(at * 1000) + " " + label] : []));
}

export function downloadRows({
  items,
  jobs,
  upgrades = [],
}: Pick<Snapshot, "items" | "jobs" | "upgrades">) {
  const byId = new Map(items.map((item) => [item.id, item]));
  const active = new Set<string>();
  const latest = new Map<string, Job>();
  for (const job of upgrades) {
    if (!job.movieId) continue;
    const prior = latest.get(job.movieId);
    if (
      !prior ||
      !job.tag.startsWith("result-") ||
      (prior.tag.startsWith("result-") && job.at > prior.at)
    )
      latest.set(job.movieId, job);
  }
  const rows: Download[] = upgrades.map((job) => {
    const [status, ...reason] = job.state.split("，");
    const settled = job.tag.startsWith("result-");
    const failed =
      job.failed ??
      (job.state === "异常" || /失败|未通过|不可用|超时|停滞|停止换源/.test(job.state));
    const history = settled && failed;
    const current = job.movieId && latest.get(job.movieId);
    const later = current && current !== job ? current.state : job.laterState;
    const followUp =
      history && later
        ? (current && !current.tag.startsWith("result-") ? "当前" : "后续") + later.split("，")[0]
        : history && job.hasRevision
          ? "该条目另有升级记录"
          : "";
    const previous = job.previousTransfer && "上次下载 · " + job.previousTransfer;
    return {
      id: job.tag,
      job,
      title: job.title,
      type: "画质升级",
      source: "upgrades",
      detail:
        job.title === privateTitle
          ? undefined
          : [
              followUp,
              reason.join("，"),
              job.comparison,
              job.transferDetail && !job.state.includes(job.transferDetail) && job.transferDetail,
              job.error !== job.transferDetail && job.error,
              previous,
              job.version.title,
            ]
              .filter(Boolean)
              .join(" · "),
      group: history ? "历史失败" : settled ? "已结束" : failed ? "异常" : "进行中",
      status: history ? "历史 · " + status : status,
    };
  });
  for (const [id, job] of Object.entries(jobs)) {
    const item = job.key ? byId.get(job.key) : undefined;
    const phase = transfer(job);
    if (job.key && phase.group !== "已结束") active.add(job.key);
    const { title, release } = releaseLabel(item, job);
    rows.push({
      id,
      job,
      title,
      type: item?.typeName || "订阅",
      source: item?.kind ?? "subscriptions",
      detail:
        title === privateTitle
          ? undefined
          : [
              job.transferDetail || job.error || job.readiness?.reason || release,
              job.previousTransfer && "上次下载 · " + job.previousTransfer,
            ]
              .filter(Boolean)
              .join(" · ") || undefined,
      ...phase,
    });
  }
  // Finished episodes must not hide a new gap in the same subscription.
  for (const item of items) {
    if (active.has(item.id)) continue;
    const checkingVideo = item.status === "订阅中" && ["movie", "av", "series"].includes(item.kind);
    if (!checkingVideo && !["待发行", "待补齐", "补齐排队中", "异常"].includes(item.status))
      continue;
    rows.push(waiting(item));
  }
  return rows.sort(
    (a, b) =>
      groups.indexOf(a.group) - groups.indexOf(b.group) || (b.job?.at ?? 0) - (a.job?.at ?? 0),
  );
}

export function scanProgress(scan: NonNullable<Snapshot["qualityScan"]>) {
  const value = scan.total > 0 ? Math.min(100, (scan.checked * 100) / scan.total) : 0;
  return {
    value,
    // Checked includes pending upgrades. Only settled checks can have no better version.
    unchanged: Math.max(0, scan.checked - scan.pending - scan.upgraded - scan.failed),
    label: (value > 0 && value < 0.1 ? "<0.1" : (Math.floor(value * 10) / 10).toFixed(1)) + "%",
  };
}

export type DownloadType = Download["source"] | "all";

export const downloadOrders = [
  { value: "default", label: "默认排序" },
  { value: "speed", label: "速度优先" },
  { value: "progress", label: "进度最高" },
  { value: "remaining", label: "进度最低" },
  { value: "newest", label: "时间最新" },
  { value: "oldest", label: "时间最早" },
] as const;
export type DownloadOrder = (typeof downloadOrders)[number]["value"];

const types = [
  { value: "all", label: "全部类型" },
  { value: "subscriptions", label: "全部订阅" },
  ...(Object.keys(mediaLabels) as Kind[]).map((value) => ({
    value,
    label: "订阅 · " + (value === "av" ? "私密视频" : mediaLabels[value]),
  })),
  { value: "upgrades", label: "画质升级" },
] as const;

function matchesType(row: Download, type: DownloadType) {
  if (type === "all") return true;
  if (type === "subscriptions") return row.source !== "upgrades";
  return row.source === type;
}

export function downloadTypes(rows: Download[], type: DownloadType) {
  return types.filter(
    ({ value }) => value === "all" || value === type || rows.some((row) => matchesType(row, value)),
  );
}

export function progressJob(row: Download) {
  const { job, group } = row;
  if (
    group === "已结束" ||
    group === "历史失败" ||
    !job ||
    job.tag?.startsWith("result-") ||
    !Number.isFinite(job.progress)
  )
    return;
  if (row.source === "upgrades" && job?.tag?.startsWith("queued-")) return;
  return job;
}

function downloadSpeed(job: Job) {
  if (!Number.isFinite(job.progress) || job.progress >= 1) return;
  if (!["downloading", "forcedDL", "下载中"].includes(job.state)) return;
  return job.speed && Number.isFinite(job.speed) && job.speed > 0 ? job.speed : 0;
}

function metric(row: Download, order: DownloadOrder) {
  // For a result, at is the displayed finish time. Pending rows have no time.
  if (order === "newest" || order === "oldest")
    return row.job && row.job.at > 0 ? row.job.at : undefined;
  const job = progressJob(row);
  if (!job) return;
  return order === "speed" ? downloadSpeed(job) : job.progress;
}

function ordered(rows: Download[], order: DownloadOrder) {
  if (order === "default") return rows;
  const ascending = order === "oldest" || order === "remaining";
  return [...rows].sort((a, b) => {
    const left = metric(a, order);
    const right = metric(b, order);
    if (left === right) return 0;
    if (left === undefined) return 1;
    if (right === undefined) return -1;
    return ascending ? left - right : right - left;
  });
}

export function downloadFilters(
  matches: Download[],
  group: DownloadGroup,
  status: string,
  type: DownloadType = "all",
  order: DownloadOrder = "default",
) {
  const rows = type === "all" ? matches : matches.filter((row) => matchesType(row, type));
  const groupOptions = (["全部", ...groups] as const).map((value) => {
    const count = value === "全部" ? rows.length : rows.filter((row) => row.group === value).length;
    return { value, count, label: value + " " + count };
  });
  const scoped = group === "全部" ? rows : rows.filter((row) => row.group === group);
  const counts = new Map<string, number>();
  for (const row of scoped) counts.set(row.status, (counts.get(row.status) ?? 0) + 1);
  // Keep the chosen badge visible when a refresh or search removes its last match.
  if (status && !counts.has(status)) counts.set(status, 0);
  return {
    groupOptions,
    statusOptions: [
      { value: "", label: "全部状态" },
      ...Array.from(counts, ([value, count]) => ({ value, label: value + " " + count })),
    ],
    selected: ordered(status ? scoped.filter((row) => row.status === status) : scoped, order),
  };
}

function formatSpeed(speed: number) {
  if (!speed) return "0 B/s";
  return speed >= 1048576
    ? (speed / 1048576).toFixed(2) + " MiB/s"
    : speed >= 1024
      ? Math.round(speed / 1024) + " KiB/s"
      : Math.max(1, Math.round(speed)) + " B/s";
}

export function transferSummary(rows: Download[]) {
  let downloading = 0;
  let stalled = 0;
  let speed = 0;
  for (const row of rows) {
    const job = progressJob(row);
    if (!job) continue;
    if (row.status === "下载停滞") stalled++;
    const rate = downloadSpeed(job);
    if (rate !== undefined) {
      downloading++;
      speed += rate;
    }
  }
  return { downloading, stalled, rate: formatSpeed(speed) };
}

export function transferProgress(job: Job) {
  if (!Number.isFinite(job.progress)) return;
  const value = job.progress >= 1 ? 100 : Math.min(99.9, Math.max(0, job.progress * 100));
  const speed = downloadSpeed(job);
  return {
    value,
    label:
      (value > 0 && value < 0.1 ? "<0.1" : (Math.floor(value * 10) / 10).toFixed(1)) +
      "%" +
      (speed ? " · " + formatSpeed(speed) : ""),
  };
}
