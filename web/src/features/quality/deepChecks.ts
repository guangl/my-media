const labels = {
  paused: "已暂停",
  cancelled: "已取消",
  queued: "等待",
  running: "检查中",
  failed: "未能完成检查",
  done: "已检查",
};

type Finding = { kind: string; at: number; offsetMs?: number; byteOffset?: number };
export type DeepCheck = {
  id: string;
  path: string;
  status: keyof typeof labels;
  due: string;
  stale: boolean;
  findings: Finding[];
};

export function findingLocation(f: Finding): string {
  // Decoder progress is approximate when the demuxer skips corrupt packets.
  if (f.byteOffset !== undefined) return "字节偏移 " + f.byteOffset;
  if (f.offsetMs !== undefined)
    return "音轨" + (f.offsetMs > 0 ? "延后" : "提前") + Math.abs(f.offsetMs) + " 毫秒";
  return f.at.toFixed(1) + " 秒";
}

export type ReviewRow = Pick<DeepCheck, "id" | "path" | "due" | "findings"> & {
  label: string;
  limited: boolean;
  needsReview: boolean;
};

export function reviewChecks(checks: DeepCheck[], filter: string, path: string) {
  const rows: ReviewRow[] = [];
  const term = path.trim().toLowerCase();
  const selectedKind = filter.startsWith("kind:") ? filter.slice(5) : "";
  // A poll may drop the last file of the selected kind. Keep the filter visible until cleared.
  const kinds = new Set<string>();
  if (selectedKind) kinds.add(selectedKind);
  for (const check of checks) {
    // The path now points to a different version. Never use the old findings, even for filters.
    const current = check.stale ? [] : check.findings;
    for (const f of current) kinds.add(f.kind);
    if (term && !check.path.toLowerCase().includes(term)) continue;
    const failed = !check.stale && check.status === "failed";
    const needsReview = check.stale || failed || current.length > 0;
    const findings = selectedKind ? current.filter((f) => f.kind === selectedKind) : current;
    if (
      (filter === "review" && !needsReview) ||
      (filter === "stale" && !check.stale) ||
      (filter === "failed" && !failed) ||
      ((filter === "findings" || selectedKind) && !findings.length)
    )
      continue;
    rows.push({
      id: check.id,
      path: check.path,
      due: check.due,
      label: check.stale ? "文件已变化" : labels[check.status],
      findings,
      limited: current.length >= 500,
      needsReview,
    });
  }
  return {
    rows,
    issues: rows.filter((row) => row.needsReview),
    kinds: [...kinds].sort((a, b) => a.localeCompare(b, "zh-CN")),
  };
}

export function* issueRows(issues: ReviewRow[]) {
  yield ["文件路径", "深检状态", "计划时间", "可疑片段类型", "位置", "备注"];
  for (const row of issues) {
    const file = [row.path, row.label, row.due];
    if (!row.findings.length) yield [...file, "", "", ""];
    for (const f of row.findings)
      yield [...file, f.kind, findingLocation(f), row.limited ? "仅保留前 500 个时间点" : ""];
  }
}
