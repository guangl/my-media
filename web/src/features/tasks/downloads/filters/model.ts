import { searchText } from "../../../subscriptions/model";
import { downloadFilters, downloadTypes } from "../model";
import type { Download, DownloadGroup, DownloadOrder, DownloadType } from "../model";
import { filterFailures } from "../triage/filters";

export type Filters = {
  group: DownloadGroup;
  status: string;
  type: DownloadType;
  search: string;
  source: string;
  downloader: string;
  from: string;
  until: string;
  reason: string;
  order: DownloadOrder;
};

export const localDefaults: Omit<Filters, "group"> = {
  status: "",
  type: "all",
  search: "",
  source: "",
  downloader: "",
  from: "",
  until: "",
  reason: "",
  order: "default",
};
export const defaults: Filters = { ...localDefaults, group: "全部" };

export function taskSource(row: Download) {
  if (row.source !== "upgrades") return "订阅下载";
  // Both manual checks and historical rechecks can have monthly=false.
  if (row.job?.monthly === true) return "月检";
  if (row.job?.monthly === false) return "非月检";
  return "来源未标明";
}

function downloader(row: Download) {
  return row.job?.downloader?.trim() || "未标明";
}

export function filterChoices(rows: Download[], filters: Filters) {
  const engines = new Set(rows.map(downloader));
  if (filters.downloader) engines.add(filters.downloader);
  return {
    typeOptions: downloadTypes(rows, filters.type),
    sourceOptions: [
      { value: "", label: "全部来源" },
      ...["订阅下载", "画质升级", "月检", "非月检", "来源未标明"].map((value) => ({
        value,
        label: value,
      })),
    ],
    downloaderOptions: [
      { value: "", label: "全部下载器" },
      ...Array.from(engines)
        .sort()
        .map((value) => ({ value, label: value })),
    ],
  };
}

function localMidnight(value: string, nextDay = false) {
  const date = new Date(value + "T00:00:00");
  if (nextDay) date.setDate(date.getDate() + 1);
  return date.getTime() / 1000;
}

export function downloadView(rows: Download[], filters: Filters) {
  const { group, status, source: choice, order } = filters;
  const text = searchText(filters.search);
  const from = filters.from ? localMidnight(filters.from) : -Infinity;
  const until = filters.until ? localMidnight(filters.until, true) : Infinity;
  const invalidRange = from >= until;
  const matches = rows.filter((row) => {
    if (choice) {
      if (choice === "画质升级" ? row.source !== "upgrades" : choice !== taskSource(row))
        return false;
    }
    if (filters.downloader && filters.downloader !== downloader(row)) return false;
    if (filters.from || filters.until) {
      const at = row.job?.at;
      if (!at || at <= 0 || at < from || at >= until) return false;
    }
    // Use only the public row, never a raw release title, file path or job identifier.
    return (
      !text ||
      [row.title, row.status, row.detail, row.type, taskSource(row), row.job?.downloader].some(
        (part) => part && searchText(part).includes(text),
      )
    );
  });
  const view = downloadFilters(matches, group, status, filters.type, order);
  return {
    ...filterChoices(rows, filters),
    ...view,
    ...filterFailures(view.selected, filters.reason),
    invalidRange,
  };
}
