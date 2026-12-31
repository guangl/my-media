import { searchText } from "../../../subscriptions/model";
import { downloadFilters } from "../model";
import type { Download, DownloadGroup } from "../model";

export const localDefaults = {
  status: "",
  type: "",
  source: "",
  downloader: "",
  search: "",
  reason: "",
};
export type Filters = typeof localDefaults & { group: DownloadGroup };
export const defaults: Filters = { ...localDefaults, group: "全部" };

export function taskSource(row: Download) {
  if (row.type !== "画质升级") return "订阅";
  // Both manual checks and historical rechecks can have monthly=false.
  if (row.job?.monthly === true) return "月检";
  if (row.job?.monthly === false) return "非月检";
  return "来源未标明";
}

function downloader(row: Download) {
  return row.job?.downloader || "下载器未标明";
}

// Use this attempt's result only. The displayed detail can include another attempt,
// a later outcome and arbitrary release names that happen to contain error terms.
function failureReason({ job }: Download) {
  const [state, detail] = job?.state.split("，", 2) ?? [];
  switch (state) {
    case "下载失败":
      if (
        [detail, job?.transferDetail].some((value) =>
          /^(?:qBittorrent 拒绝任务|迅雷拒绝任务|迅雷 · 根据版权方要求，无法帮您下载)$/u.test(
            value ?? "",
          ),
        )
      )
        return "下载器拒绝";
      if (job?.transferDetail === "qBittorrent · 下载文件缺失（missingFiles）")
        return "下载文件缺失";
      return "下载失败";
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
    default:
      return "其他或未说明";
  }
}

function options(rows: Download[], value: (row: Download) => string, chosen: string, all: string) {
  const values = new Set(rows.map(value));
  if (chosen) values.add(chosen);
  return [{ value: "", label: all }, ...Array.from(values, (label) => ({ value: label, label }))];
}

export function filterDownloads(rows: Download[], filters: Filters) {
  const { group, status, type, source, downloader: engine, search, reason } = filters;
  const text = searchText(search);
  const matches = rows.filter(
    (row) =>
      (!type || row.type === type) &&
      (!source || taskSource(row) === source) &&
      (!engine || downloader(row) === engine) &&
      (!text ||
        [row.title, row.status, row.detail, row.type, taskSource(row), row.job?.downloader].some(
          (field) => field && searchText(field).includes(text),
        )),
  );
  const { groupOptions, statusOptions, selected } = downloadFilters(matches, group, status);
  const counts = new Map<string, number>();
  let results = selected;
  if (group === "历史失败") {
    results = selected.filter((row) => {
      const key = failureReason(row);
      counts.set(key, (counts.get(key) ?? 0) + 1);
      return !reason || key === reason;
    });
    if (reason && !counts.has(reason)) counts.set(reason, 0);
  }
  return {
    groupOptions,
    statusOptions,
    typeOptions: options(rows, (row) => row.type, type, "全部类型"),
    sourceOptions: options(rows, taskSource, source, "全部来源"),
    downloaderOptions: options(rows, downloader, engine, "全部下载器"),
    reasonOptions: counts.size
      ? [
          { value: "", label: "全部原因 " + selected.length },
          ...Array.from(counts)
            .sort((a, b) => b[1] - a[1])
            .map(([value, count]) => ({ value, label: value + " " + count })),
        ]
      : [],
    results,
  };
}
