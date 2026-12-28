export const names = {
  metadata: "元数据刷新",
  subtitle: "画面核查与字幕处理",
  segment: "片段分析",
  deep: "深度检查",
  file: "文件整理",
};
export const states: Record<string, string> = {
  queued: "等待",
  paused: "已暂停",
  cancelled: "已取消",
  running: "执行中",
  failed: "失败",
  done: "完成",
  interrupted: "中断",
  stopped: "已停止",
};
export type Kind = keyof typeof names;
export type Limit = {
  kind: Kind;
  revision: number;
  slots: number;
  cooldown: number;
  idle?: boolean;
  retries?: number;
  delay?: number;
};
export type Row = {
  available?: number;
  scanning?: boolean;
  blocked?: boolean;
  kind: Kind;
  updated: string;
  status: string;
  detail: string;
  phase?: string;
  source: string;
  control: string | null;

  failures: number;
  retry_at: string | null;
  progress: number | null;
  total: number | null;
  elapsed: number | null;
  typical?: number | null;
};
export type WindowPlan = {
  kind: Kind;
  minutes: number;
  cron: string;
  due: string | null;
  open: boolean;
};
export type Snapshot = {
  cooldownLeft?: number | null;
  playing?: boolean;
  windows?: WindowPlan[];
  speed?: number;
  pending?: number;
  limits: Limit[];
  recent: Row[];
};
export type Change =
  | Limit
  | (Pick<WindowPlan, "kind" | "minutes" | "cron"> & { revision: number })
  | { kind: Kind; action: string; tokens: string[] };
export const groups = [
  ["running", "执行中"],
  ["queued", "等待中"],
  ["paused", "已暂停"],
  ["attention", "需要处理"],
  ["done", "已完成"],
  ["cancelled", "已取消"],
] as const;
export function bucket(status: string) {
  if (status === "completed") return "done";
  return groups.some(([key]) => key === status) ? status : "attention";
}
export const actions = [
  ["pause", "暂停", ["queued", "running"]],
  ["resume", "继续", ["paused"]],
  ["cancel", "取消任务", ["queued", "running", "paused"]],
  ["retry", "重试", ["failed", "cancelled"]],
] as const;
export function remaining(elapsed: number, done: number, total: number, typical?: number | null) {
  if (elapsed <= 0) return null;
  if (total > 0 && done > 0)
    return done < total ? Math.ceil((elapsed * (total - done)) / done) : null;
  return typical && typical > elapsed ? Math.ceil(typical - elapsed) : null;
}

export function pace(speed: number, pending: number) {
  if (!pending) return "";
  if (speed <= 0) return "等待估算";
  const minutes = Math.ceil(pending / speed);
  if (minutes < 60) return minutes + " 分钟";
  const rest = minutes % 60;
  return Math.floor(minutes / 60) + " 小时" + (rest ? " " + rest + " 分钟" : "");
}

export function mergeJobs(kind: Kind, pages: Row[][]) {
  const seen = new Set<string>();
  return pages.flat().filter((row) => {
    if (row.kind !== kind || (row.control && seen.has(row.control))) return false;
    if (row.control) seen.add(row.control);
    return true;
  });
}

export function jobDuration(seconds: number) {
  const whole = Math.max(0, Math.floor(seconds));
  if (whole < 60) return whole + " 秒";
  const minutes = Math.floor(whole / 60);
  const rest = whole % 60;
  return minutes + " 分" + (rest ? " " + rest + " 秒" : "钟");
}
