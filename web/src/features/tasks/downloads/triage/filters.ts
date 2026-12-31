import type { Download } from "../model";

// Classify only this attempt. Release names, previous failures and later
// successes can all appear in the rendered detail of a transfer.
function failureReason({ group, job, detail }: Download) {
  if (group !== "异常" && group !== "历史失败") return "";
  const state = job?.state.split("，", 1)[0];
  switch (state) {
    case "下载超时":
    case "下载停滞":
    case "核验未通过":
    case "资源检查失败":
      return state;
    case "原文件已变动":
    case "文件已变动":
    case "文件不可用":
      return "文件变动或不可用";
    case "请先匹配作品资料":
      return "资料或入库待核对";
  }
  const message = job ? [job.state, job.transferDetail, job.error].join(" ") : (detail ?? "");
  if (/版权方|版权限制/.test(message)) return "版权限制";
  if (/空间不足|No space left/.test(message)) return "空间不足";
  if (/missingFiles|文件缺失|No such file/.test(message)) return "下载文件缺失";
  if (/文件不可用|文件已变动/.test(message)) return "文件变动或不可用";
  if (/权限|只读|Permission denied|Read-only file/.test(message)) return "读写受限";
  if (/核验未通过|核验失败/.test(message)) return "核验未通过";
  if (/停滞/.test(message)) return "下载停滞";
  if (/超时|timed out/.test(message)) return "下载超时";
  if (/拒绝任务/.test(message)) return "下载器拒绝";
  if (/资源检查失败|检索失败|查询失败/.test(message)) return "资源检查失败";
  if (/下载失败/.test(message)) return "下载失败";
  return "其他或未说明";
}

export function filterFailures(rows: Download[], reason: string) {
  const counts = new Map<string, number>();
  let failed = 0;
  const selected = rows.filter((row) => {
    const key = failureReason(row);
    if (key) {
      failed++;
      counts.set(key, (counts.get(key) ?? 0) + 1);
    }
    return !reason || key === reason;
  });
  if (reason && !counts.has(reason)) counts.set(reason, 0);
  const reasonOptions = counts.size
    ? [
        { value: "", label: "全部原因 " + failed, count: failed },
        ...Array.from(counts)
          .sort((a, b) => b[1] - a[1])
          .map(([value, count]) => ({ value, count, label: value + " " + count })),
      ]
    : [];
  return { selected, reasonOptions };
}
