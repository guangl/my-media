type RecordStatus = {
  action?: string;
  id: string;
  status: "running" | "done" | "stopped" | "interrupted";
  count: number;
};

export function fileOutcome(token: string, history: RecordStatus[]) {
  const entry = history.find((job) => job.id === token);
  if (!entry) {
    return "无法确认本次操作结果。请刷新近期操作并核对磁盘上的文件，切勿直接重试。";
  }
  switch (entry.status) {
    case "done":
      if (entry.action === "delete") return "记录显示删除已结束，但未核实删除回执。请勿直接重试。";
      return "近期操作显示本次已完成，共处理 " + entry.count + " 个文件，无需重试。";
    case "running":
      return "本次操作仍在执行，请稍后刷新近期操作，勿重复提交。";
    case "stopped":
    case "interrupted":
      return (
        "本次操作已停止，记录显示已处理 " +
        entry.count +
        " 个文件。请逐项核对磁盘上的文件后再重新预览。"
      );
  }
}

export type Source = {
  id: string;
  path: string;
  revision: string;
  series?: string;
  workKey?: string;
};
type FileEntry = { item?: string | null; path: string; target?: string | null };
type Manifest = { token: string; action: string; files: FileEntry[]; subscriptions?: string[] };

export function validSelection(rows: Source[]) {
  return (
    rows.length > 0 &&
    rows.length <= 100 &&
    new Set(rows.map((r) => r.id)).size === rows.length &&
    rows.every(
      (r) =>
        !!r.id && !!r.path && /^\d+$/u.test(r.revision) && Number.isSafeInteger(Number(r.revision)),
    )
  );
}

export async function deletionSources(
  selection: Source[],
  scope: string,
  versions: (id: string) => Promise<Source[]>,
  episodes: (series: string, after: string) => Promise<{ items: Source[]; next: string }>,
) {
  const sources = new Map<string, Source>();
  const groups = new Set<string>();
  for (const anchor of selection) {
    if (scope === "version" || (scope === "work" && !anchor.series)) {
      sources.set(anchor.id, anchor);
    } else if (scope === "episode") {
      if (!sources.has(anchor.id)) {
        for (const row of await versions(anchor.id)) sources.set(row.id, row);
      }
    } else if (scope === "work" && anchor.workKey && anchor.series) {
      if (groups.has(anchor.workKey)) continue;
      groups.add(anchor.workKey);
      const seen = new Set<string>();
      let after = "";
      do {
        if (seen.has(after)) throw new Error("分集列表分页异常，请刷新后重试。");
        seen.add(after);
        const page = await episodes(anchor.series, after);
        for (const row of page.items) {
          if (row.workKey === anchor.workKey && row.series === anchor.series)
            sources.set(row.id, row);
        }
        after = page.next;
      } while (after);
    } else throw new Error("无法确认删除范围，请刷新媒体库。");
  }
  for (const row of selection) {
    const match = sources.get(row.id);
    if (!match || match.path !== row.path || match.revision !== row.revision)
      throw new Error("所选文件已变化，请刷新媒体库。");
  }
  return sources;
}

function attachment(path: string, stems: Set<string>) {
  if (!/\.(?:nfo|jpg|png|webp|srt|vtt|ass|ssa|sup|idx|sub|mks|mka)$/iu.test(path)) return false;
  const split = path.lastIndexOf("/");
  const dir = path.slice(0, split + 1);
  const parent = dir.replace(/\/(?:subs?|subtitles|字幕)\/$/iu, "/");
  const name = path.slice(split + 1);
  for (const match of name.matchAll(/[.-]/gu)) {
    const stem = name.slice(0, match.index);
    if (stems.has(dir + stem) || stems.has(parent + stem)) return true;
  }
  return false;
}

export function matchesDeletion(
  plan: Manifest,
  sources: Map<string, Source> | undefined,
  undoTargets?: (string | undefined)[],
  deleteSubscriptions = false,
) {
  if (
    (plan.subscriptions !== undefined &&
      (!Array.isArray(plan.subscriptions) ||
        ((!deleteSubscriptions || undoTargets) && plan.subscriptions.length > 0) ||
        plan.subscriptions.some((label) => typeof label !== "string" || !label.trim()))) ||
    plan.action !== "delete" ||
    !/^([0-9a-f]{8}-)([0-9a-f]{4}-){3}[0-9a-f]{12}$/iu.test(plan.token) ||
    !plan.files?.length
  )
    return false;
  const paths = new Set(plan.files.map((f) => f.path));
  if (paths.size !== plan.files.length || plan.files.some((f) => !f.path || f.target != null))
    return false;
  if (undoTargets) {
    return (
      undoTargets.length === paths.size &&
      new Set(undoTargets).size === paths.size &&
      undoTargets.every((path) => !!path && paths.has(path))
    );
  }
  if (!sources?.size) return false;
  const missing = new Map(sources);
  const stems = new Set([...sources.values()].map((row) => row.path.replace(/\.[^./]+$/u, "")));
  for (const f of plan.files) {
    if (f.item == null) {
      if (!attachment(f.path, stems)) return false;
    } else if (missing.get(f.item)?.path !== f.path || !missing.delete(f.item)) return false;
  }
  return missing.size === 0;
}

export function verifiedDeletion(
  plan: Manifest,
  receipt: { completed?: number; verifiedDelete?: string; deletedSubscriptions?: number } | null,
) {
  return (
    receipt?.verifiedDelete === plan.token &&
    receipt.completed === plan.files.length &&
    (receipt.deletedSubscriptions ?? 0) === (plan.subscriptions?.length ?? 0)
  );
}

export function matchesRename(plan: Manifest, selection: Source[]) {
  if (plan.action !== "move" || !validSelection(selection) || !plan.files.length || !plan.token)
    return false;
  const pending = new Map(selection.map((item) => [item.id, item.path]));
  const seen = new Set<string>();
  const targets = new Set<string>();
  let changed = false;
  for (const { path, target, item } of plan.files) {
    const slash = path.lastIndexOf("/");
    if (
      !target ||
      slash < 0 ||
      path === target ||
      target.lastIndexOf("/") !== slash ||
      path.slice(0, slash) !== target.slice(0, slash) ||
      target.slice(slash + 1).startsWith(".") ||
      !target.slice(slash + 1) ||
      seen.has(path) ||
      targets.has(target)
    )
      return false;
    if (item) {
      if (pending.get(item) !== path) return false;
      pending.delete(item);
      changed = true;
    }
    seen.add(path);
    targets.add(target);
  }
  return changed;
}
