import type { Row } from "../queue";

function failureReason(row: Row) {
  const detail = row.detail?.trim() || "未提供失败原因";
  if (row.kind !== "subtitle") return detail;
  // The dashboard prefixes subtitle errors with the stage, including its progress.
  return detail
    .replace(/^(画面核查|翻译和校对字幕) \d+\/\d+(?= · |$)/, "$1")
    .replace(/^本地音轨转写 \d+%(?= · |$)/, "本地音轨转写");
}

export function failureSummary(rows: Row[], reason: string) {
  const counts = new Map<string, number>();
  const matches: Row[] | undefined = reason ? [] : undefined;
  let count = 0;
  for (const row of rows) {
    if (row.status !== "failed") continue;
    const key = failureReason(row);
    counts.set(key, (counts.get(key) ?? 0) + 1);
    count++;
    if (key === reason) matches?.push(row);
  }
  // A refresh may resolve the last match. Keep the filter active until cleared.
  if (reason && !counts.has(reason)) counts.set(reason, 0);
  const options = [...counts]
    .sort(([, a], [, b]) => b - a)
    .map(([value, n]) => ({ value, label: n + " 项 · " + value }));
  return { reason, count, options, matches };
}
