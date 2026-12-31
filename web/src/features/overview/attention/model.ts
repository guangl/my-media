import type { Snapshot as Subscriptions } from "../../subscriptions/model";
import { needsAttention } from "../../subscriptions/watchlist/model";
import { downloadRows, groups } from "../../tasks/downloads/model";
import type { Row } from "../../tasks/queue";
import { bucket, names } from "../../tasks/queue";

export function subscriptionSummary(
  data: Pick<Subscriptions, "items" | "jobs" | "upgrades" | "preview" | "live" | "downloader">,
) {
  const rows = downloadRows(data);
  return {
    schedule: data.preview ? "仅模拟" : data.live ? "自动调度中" : "调度已暂停",
    downloader: !data.downloader
      ? "未配置下载器"
      : data.downloader.connected
        ? "下载器在线"
        : "下载器离线",
    attention: data.items.filter(needsAttention).length,
    downloads: groups
      .filter((group) => group !== "已结束")
      .map((group) => ({
        group,
        count: rows.filter((r) => r.group === group).length,
      })),
  };
}

export function queueSummary(rows: Pick<Row, "kind" | "status" | "available">[]) {
  return (Object.keys(names) as Row["kind"][]).map((kind) => {
    const matching = rows.filter((row) => row.kind === kind && bucket(row.status) === "attention");
    // The server repeats the full bucket size on each task in its first page.
    return { kind, name: names[kind], count: matching[0]?.available ?? matching.length };
  });
}
