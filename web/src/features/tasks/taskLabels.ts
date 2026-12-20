export const labels: Record<string, string> = {
  all: "全部状态",
  queued: "等待中",
  running: "扫描中",
  completed: "已完成",
  failed: "失败",
  paused: "已暂停",
  cancelled: "已取消",
};

export const triggers: Record<string, string> = {
  initial: "首次扫描",
  manual: "手动扫描",
  recovery: "目录恢复",
  cron: "定时扫描",
  event: "事件触发",
  reconcile: "周期核对",
};

export const scanActions: [string, string, string[]][] = [
  ["pause", "暂停", ["queued", "running"]],
  ["resume", "继续", ["paused"]],
  ["cancel", "取消", ["queued", "running", "paused"]],
  ["retry", "重试", ["failed"]],
];

// Scans are newest first. Only retry the latest failure for each library.
export function actionableScans<T extends { library: string; status: string }>(tasks: T[]) {
  const seen = new Set<string>();
  const active = new Set(
    tasks.filter((t) => ["running", "paused", "queued"].includes(t.status)).map((t) => t.library),
  );
  return tasks.filter((t) => {
    const stale = seen.has(t.library) || active.has(t.library);
    seen.add(t.library);
    return t.status === "failed"
      ? !stale
      : scanActions.some(([, , states]) => states.includes(t.status));
  });
}
