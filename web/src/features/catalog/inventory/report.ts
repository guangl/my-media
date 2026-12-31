import type { CatalogItem } from "../../../gen/mymedia/v1/system_pb";
import { states } from "../../libraries/options";

const captions = new Map([
  ["track", "可切换中文"],
  ["hard", "仅中文硬字幕"],
  ["missing", "缺中文字幕"],
]);

// Keep only the columns used for review and export, even for large libraries.
export function inventoryRow(item: CatalogItem) {
  const { id, title, season, episode, state, refreshFailed, path, measuredSeconds } = item;
  return {
    id,
    title,
    season,
    episode,
    path,
    state,
    refreshFailed,
    privateTitle: item.provider === "av",
    caption: captions.get(item.chineseSubtitles) ?? "字幕待核实",
    quality: item.videoResolution.toUpperCase() || "未知",
    video: item.videoCodec.toUpperCase(),
    audio: item.audioCodecs.map((v) => v.toUpperCase()).join(" / "),
    range: item.dynamicRange,
    seconds: Number.isFinite(measuredSeconds) && measuredSeconds > 0 ? measuredSeconds : 0,
  };
}

export type InventoryRow = ReturnType<typeof inventoryRow>;

export const checks = [
  { label: "全部", matches: () => true },
  {
    label: "文件异常",
    matches: (row: InventoryRow) => ["error", "missing", "held", "offline"].includes(row.state),
  },
  { label: "未匹配", matches: (row: InventoryRow) => row.state === "review" },
  { label: "刷新失败", matches: (row: InventoryRow) => row.refreshFailed },
  { label: "缺中文字幕", matches: (row: InventoryRow) => row.caption === "缺中文字幕" },
  { label: "字幕待核实", matches: (row: InventoryRow) => row.caption === "字幕待核实" },
];

export function qualityBreakdown(rows: InventoryRow[]) {
  const counts = new Map<string, number>();
  for (const row of rows) counts.set(row.quality, (counts.get(row.quality) ?? 0) + 1);
  return Array.from(counts, ([label, count]) => ({ label, count })).sort(
    (a, b) => b.count - a.count || a.label.localeCompare(b.label),
  );
}

export function stateLabel(row: InventoryRow) {
  return (states[row.state] || "状态未知") + (row.refreshFailed ? " · 刷新失败" : "");
}

// Quote every field and guard spreadsheet formulas even after leading whitespace.
function csvCell(value: string) {
  const text = /^[\s\p{Cc}]*[=+@\-＝＋＠－]/u.test(value) ? "'" + value : value;
  return '"' + text.replaceAll('"', '""') + '"';
}

export function inventoryCsv(rows: InventoryRow[], paths: boolean) {
  const header = [
    "条目 ID",
    "名称",
    "季",
    "集",
    "状态",
    "中文字幕",
    "分辨率",
    "视频编码",
    "音频编码",
    "动态范围",
    "时长（秒）",
  ];
  if (paths) header.push("文件路径");
  const lines = rows.map((row) => {
    const fields = [
      row.id,
      row.title,
      row.season,
      row.episode,
      stateLabel(row),
      row.caption,
      row.quality,
      row.video,
      row.audio,
      row.range,
      row.seconds ? String(row.seconds) : "",
    ];
    if (paths) fields.push(row.path);
    return fields.map(csvCell).join(",");
  });
  return "\uFEFF" + [header.join(","), ...lines, ""].join("\r\n");
}
