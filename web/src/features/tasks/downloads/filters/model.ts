import { searchText } from "../../../subscriptions/model";
import { downloadFilters, transferJob } from "../model";
import type { Download, DownloadGroup } from "../model";

export const orders = [
  "默认分组",
  "时间从新到旧",
  "时间从旧到新",
  "速度从快到慢",
  "进度从高到低",
  "进度从低到高",
] as const;
type Order = (typeof orders)[number];

export type Filters = {
  group: DownloadGroup;
  status: string;
  search: string;
  source: string;
  downloader: string;
  from: string;
  until: string;
  order: Order;
};

export const defaults: Filters = {
  group: "全部",
  status: "",
  search: "",
  source: "",
  downloader: "",
  from: "",
  until: "",
  order: "默认分组",
};

function source(row: Download) {
  if (row.type !== "画质升级") return row.type === "订阅" ? "订阅" : row.type + "订阅";
  // Only some upgrade results carry the scheduler's explicit provenance.
  if (row.job?.monthly === true) return "月检";
  if (row.job?.monthly === false) return "手动检查";
  return "未标明来源的升级";
}

function downloader(row: Download) {
  return row.job?.downloader || "未标明";
}

export function filterChoices(rows: Download[], filters: Filters) {
  // Keep a selected option even if the last matching record has just left the snapshot.
  const sources = new Set(["订阅", "画质升级", "月检", "手动检查", "未标明来源的升级"]);
  const downloaders = new Set<string>();
  for (const row of rows) {
    sources.add(source(row));
    downloaders.add(downloader(row));
  }
  if (filters.source) sources.add(filters.source);
  if (filters.downloader) downloaders.add(filters.downloader);
  return {
    sources: [{ value: "", label: "全部来源" }, ...sources],
    downloaders: [{ value: "", label: "全部下载器" }, ...downloaders],
  };
}

function localMidnight(value: string, nextDay = false) {
  const date = new Date(value + "T00:00:00");
  if (nextDay) date.setDate(date.getDate() + 1);
  return date.getTime() / 1000;
}

function orderValue(row: Download, order: Order) {
  const at = row.job?.at;
  if (order === "时间从新到旧") return at && at > 0 ? -at : Infinity;
  if (order === "时间从旧到新") return at && at > 0 ? at : Infinity;
  const job = transferJob(row);
  if (!job) return Infinity;
  if (order === "速度从快到慢") return job.progress < 1 ? -(job.speed || 0) : Infinity;
  return order === "进度从高到低" ? -job.progress : job.progress;
}

export function downloadView(rows: Download[], filters: Filters) {
  const { group, status, source: choice, order } = filters;
  const text = searchText(filters.search);
  const from = filters.from ? localMidnight(filters.from) : -Infinity;
  const until = filters.until ? localMidnight(filters.until, true) : Infinity;
  const invalidRange = from >= until;
  const matches = rows.filter((row) => {
    if (choice) {
      const category = row.type === "画质升级" ? "画质升级" : "订阅";
      if (choice !== category && choice !== source(row)) return false;
    }
    if (filters.downloader && filters.downloader !== downloader(row)) return false;
    if (filters.from || filters.until) {
      const at = row.job?.at;
      if (!at || at <= 0 || at < from || at >= until) return false;
    }
    // Use only the public row, never a raw release title, file path or job identifier.
    return (
      !text ||
      [row.title, row.status, row.detail].some((part) => part && searchText(part).includes(text))
    );
  });
  const view = downloadFilters(matches, group, status);
  // Filter first so the status menu retains its original order across sort changes.
  if (order !== "默认分组") {
    view.selected.sort((a, b) => orderValue(a, order) - orderValue(b, order));
  }
  return { ...view, invalidRange };
}
