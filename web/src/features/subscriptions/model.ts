export const labels = {
  anime: "番剧",
  movie: "电影",
  series: "电视剧",
  av: "AV 番号",
  novel: "小说",
  comic: "漫画",
  music: "音乐",
};
export type Kind = keyof typeof labels;
export type VideoKind = "av" | "movie" | "series";

export function isVideoKind(kind: Kind): kind is VideoKind {
  return kind === "av" || kind === "movie" || kind === "series";
}

export type Show = {
  credit?: Details;
  releaseDate?: string;
  upcoming?: boolean;
  image?: string;
  poster?: string;
  updated?: number;
  kind: Kind;
  title: string;
  ref?: string;
  source?: string;
  year?: number;
  season?: number;
  originalTitle?: string;
  bgm: number;
  day: number;
  airTime?: string;
  episode?: number;
  total?: number;
  enabled: boolean;
};
export type Job = {
  downloader?: string;
  submittedAt?: number;
  stoppedAt?: number;
  failed?: boolean;
  monthly?: boolean;
  laterState?: string;
  comparison?: string;
  hasRevision?: boolean;
  transferDetail?: string;
  previousTransfer?: string;
  movieId?: string;
  n?: number;
  readiness?: { ready: boolean; reason: string };
  key?: string;
  title: string;
  state: string;
  progress: number;
  at: number;
  tag: string;
  error?: string;
  path?: string;
  speed?: number;
};
export type Details = {
  performerCount?: number;
  solo?: boolean;
  upcoming?: boolean;
  title?: string;
  original?: string;
  date?: string;
  actors?: string;
  directors?: string;
  summary?: string;
  genres?: string;
  poster?: string;
};
export type Item = {
  preparation?: { metadata: string; subtitles?: string; episode?: number; details?: Details };
  id: string;
  title: string;
  image: string;
  typeName: string;
  kind: Kind;
  status: string;
  progress: string;
  downloadFraction?: number;
  downloadStatus?: string;
  hint?: string;
  updated: number;
  enabled: boolean;
};
export function searchText(value: string) {
  return value
    .normalize("NFKC")
    .toLowerCase()
    .replace(/[\p{P}\p{S}\s]+/gu, "");
}
export const subscriptionOrders = ["默认排序", "最近更新", "作品名称"] as const;
export type SubscriptionOrder = (typeof subscriptionOrders)[number];
const titles = new Intl.Collator("zh-CN", { numeric: true, sensitivity: "base" });

export function filterItems(
  items: Item[],
  text: string,
  type: string,
  status: string,
  order: SubscriptionOrder = "默认排序",
) {
  const query = searchText(text);
  const matches =
    !type && !status && !query
      ? items
      : items.filter(
          (r) =>
            (!type || type === r.typeName) &&
            (!status || status === r.status) &&
            (!query || searchText(r.title).includes(query)),
        );
  if (order === "默认排序") return matches;
  return [...matches].sort(
    (a, b) =>
      (order === "最近更新" ? b.updated - a.updated : 0) || titles.compare(a.title, b.title),
  );
}
export type Role = "director" | "actor" | "actress";
export type Person = { name: string; ref: string; hint: string };
export type PersonRule = Pick<Person, "ref" | "name"> & {
  creditFilter?: "solo" | "all";
  includeFC2?: boolean;
  key: string;
  kind: VideoKind;
  role: Role;
  enabled: boolean;
  added: number;
  at: number;
  error: string;
};

export type Snapshot = {
  pendingMigration?: number;
  qualityScan?: {
    month: string;
    recheckTotal?: number;
    recheckRemaining?: number;
    recheckPending?: number;
    checked: number;
    total: number;
    upgraded: number;
    pending: number;
    failed: number;
  };
  upgrades?: (Job & { version: { title: string } })[];
  downloader?: { connected: boolean } | null;
  anibt?: {
    connected: boolean;
    at?: number;
    matched?: number;
    added?: number;
    skipped?: number;
    error?: string;
  };
  people?: PersonRule[];
  items: Item[];
  kinds: Kind[];
  canPrepare?: boolean;
  avSource?: "multi" | "javdb-javbus" | "torrents-csv";
  sources?: Partial<Record<Kind, string>>;
  preview: boolean;
  live: boolean;
  interval: number;
  shows: Record<string, Show>;
  jobs: Record<string, Job>;
  events: { at: number; text: string }[];
};
export function subscriptionProgress(item: Pick<Item, "kind" | "progress" | "status" | "hint">) {
  const { kind, progress, status, hint } = item;
  if (kind !== "anime" && kind !== "series") return progress;
  const label = /^\d+\s*\/\s*\d+ 集$/u.test(progress) ? "已入库 " + progress : progress;
  if ((status === "待补齐" || status === "补齐排队中") && hint?.startsWith("缺少第")) {
    return label + " · " + hint.replace(/^缺少第/u, "缺第");
  }
  return label;
}

export function displaySummary(summary = "") {
  return summary.split(/^[ \t]*\[简介原文\]/m, 1)[0].trim();
}

export function displayTitle(title: string) {
  return title.replace(/(?<=\S)(?:\s*[（(]\d{4}[）)]|\s*\[tmdbid=\d+\])+$/u, "");
}

export function airSchedule(now: number) {
  const base = new Date(now + 8 * 3600000);
  const days = Array.from({ length: 7 }, (_, i) => {
    const d = new Date(+base + i * 86400000);
    const weekday = d.getUTCDay() || 7;
    return {
      weekday,
      label: "周" + "一二三四五六日"[weekday - 1],
      date: d.toISOString().slice(5, 10).replace("-", "/"),
    };
  });
  const quarter = base.getUTCFullYear() * 4 + Math.floor(base.getUTCMonth() / 3);
  return {
    days,
    quarter,
    clock: base.toISOString().slice(11, 16),
    date: base.toISOString().slice(0, 10),
  };
}
export function quarterTitle(key: number) {
  return Math.floor(key / 4) + " " + "冬春夏秋"[key % 4] + "季";
}

// Bangumi IDs are meaningful only within their type. Video sources return bgm=0
// and reuse a single reference across all seasons of a series.
export function subscriptionKey(show: Show) {
  if (!isVideoKind(show.kind)) return show.bgm;
  const ref = show.ref || (show.kind !== "av" && show.bgm > 0 ? show.bgm : null);
  return ref && JSON.stringify([show.kind, ref, show.kind === "series" ? (show.season ?? 1) : 0]);
}

// Preserve the first key returned by the service if two feeds identify the same work.
export function indexSubscriptions(shows: Snapshot["shows"], kind: Kind) {
  const byId = new Map<number | string, { id: string; show: Show }>();
  for (const [id, show] of Object.entries(shows)) {
    if (show.kind !== kind) continue;
    const key = subscriptionKey(show);
    if (key && !byId.has(key)) byId.set(key, { id, show });
  }
  return byId;
}

export function groupByWeekday(shows: Show[]) {
  const days = new Map<number, Show[]>();
  for (const show of shows) {
    const day = days.get(show.day);
    if (day) day.push(show);
    else days.set(show.day, [show]);
  }
  for (const day of days.values()) {
    day.sort((a, b) => (a.airTime ?? "99").localeCompare(b.airTime ?? "99"));
  }
  return days;
}

export function subscriptionFraction(progress: string) {
  const parts = /^\s*(\d+)\s*\/\s*(\d+)\s*$/u.exec(progress);
  if (!parts) return;
  const current = Number(parts[1]);
  const total = Number(parts[2]);
  if (Number.isSafeInteger(total) && total > 0 && current <= total) return current / total;
}

export function downloadStatus(job: Job) {
  if (["checkingUP", "checkingDL", "checkingResumeData"].includes(job.state)) return "校验中";
  return [
    "uploading",
    "stalledUP",
    "pausedUP",
    "stoppedUP",
    "forcedUP",
    "queuedUP",
    "等待入库",
  ].includes(job.state)
    ? "等待入库"
    : "确认中";
}

export function withDownloadProgress(items: Item[], jobs: Snapshot["jobs"]) {
  const active = new Map<string, Job>();
  for (const job of Object.values(jobs)) {
    if (
      job.key &&
      job.state !== "完成" &&
      job.state !== "取消" &&
      job.at >= (active.get(job.key)?.at ?? 0)
    )
      active.set(job.key, job);
  }
  return items.map((item) => {
    if (item.kind !== "av" || item.status !== "下载中") return item;
    const job = active.get(item.id);
    if (!job || !Number.isFinite(job.progress)) return { ...item, progress: "已提交下载器" };
    const fraction = Math.min(1, Math.max(0, job.progress));
    const speed = job.speed ? " · " + (job.speed / 1048576).toFixed(2) + " MiB/s" : "";
    return {
      ...item,
      downloadFraction: fraction,
      downloadStatus: fraction === 1 ? downloadStatus(job) : undefined,
      progress: fraction === 1 ? "100.0%" : Math.min(99.9, fraction * 100).toFixed(1) + "%" + speed,
    };
  });
}
