import type { CatalogItem, CatalogResponse } from "../../../gen/mymedia/v1/system_pb";
import { info, seasons } from "../../libraries/fields";
import { states } from "../../libraries/options";
import { isPrivatePath, isPrivateItem } from "../../libraries/privacy";
import { codecs } from "../mediaFacts";

const workHeader = ["作品", "年份", "季号", "集数", "缺集", "文件数", "异常文件数", "待采集数"];
const fileHeader = [
  "名称",
  "季号",
  "集号",
  "分集名称",
  "上映或播出日期",
  "入库状态",
  "资料来源",
  "来源 ID",
  "分辨率",
  "动态范围",
  "时长（秒）",
  "封装格式",
  "视频 / 音频编码",
  "中文字幕",
];
const captions: Record<string, string> = {
  track: "可切换中文",
  hard: "仅中文硬字幕",
  missing: "缺中文字幕",
  unknown: "尚未检出中文",
};

function line(values: string[]) {
  return (
    values
      .map((value) => {
        // One physical line per row. Quoting alone does not prevent formula evaluation.
        const text = (value ?? "").replace(/[\r\n\t]+/g, " ");
        const formula = /^[\s\p{Cc}\p{Cf}]*[=+@-]/u.test(text.normalize("NFKC"));
        return '"' + (formula ? "'" : "") + text.replaceAll('"', '""') + '"';
      })
      .join(",") + "\r\n"
  );
}

// Unidentified works can have the file path as their fallback title.
export function displayName(title: string) {
  return /^(?:[a-z]:)?[/\\]/i.test(title) ? (title.split(/[/\\]/).at(-1) ?? "") : title;
}

export function privateRecord(item: CatalogItem) {
  return isPrivateItem(item) || isPrivatePath(item.title);
}

function workRow(item: CatalogItem, gaps?: string) {
  return line([
    displayName(item.title),
    info(item, "year"),
    seasons(item).join("、"),
    info(item, "episodes"),
    gaps || info(item, "missing"),
    info(item, "files"),
    info(item, "issues"),
    info(item, "pending"),
  ]);
}

function fileRow(item: CatalogItem) {
  const size =
    item.videoWidth && item.videoHeight ? item.videoWidth + " × " + item.videoHeight : "";
  return line([
    displayName(item.title),
    item.season,
    item.episode,
    info(item, "episodeTitle"),
    info(item, "episodeAirDate") || info(item, "date"),
    states[item.state] ?? item.state,
    item.provider,
    item.externalId,
    item.videoResolution.toUpperCase() || size,
    item.dynamicRange.toUpperCase(),
    item.measuredSeconds > 0 ? String(item.measuredSeconds) : "",
    item.container,
    codecs(item),
    captions[item.chineseSubtitles] ?? "",
  ]);
}

type Page = Pick<CatalogResponse, "items" | "next" | "provider">;

type Inventory = {
  grouped: boolean;
  missingOnly: boolean;
  selection?: CatalogItem[];
  fetchPage: (after: string, signal: AbortSignal, gaps: boolean) => Promise<Page>;
  signal: AbortSignal;
  progress: (page: number, gaps: boolean) => void;
};

async function* pages({ fetchPage, signal, progress }: Inventory, gaps: boolean) {
  const cursors = new Set<string>();
  let after = "";
  do {
    signal.throwIfAborted();
    if (cursors.has(after)) throw new Error("Repeated catalog cursor");
    cursors.add(after);
    progress(cursors.size, gaps);
    const page = await fetchPage(after, signal, gaps);
    signal.throwIfAborted();
    if ((after || page.next) && !page.items.length) throw new Error("Empty catalog page");
    yield page;
    after = page.next;
  } while (after);
}

export async function inventoryCsv(options: Inventory) {
  const { grouped, missingOnly, selection, signal } = options;
  signal.throwIfAborted();
  // The regular works response omits gaps. Join the reconciled gap list by
  // work key, without changing the filters or pages loaded in the browser.
  const gaps = new Map<string, string>();
  const rows = new Map<string, string | undefined>();
  if (grouped && !missingOnly) {
    for await (const page of pages(options, true)) {
      for (const work of page.items) {
        if (!work.workKey) throw new Error("Missing gap identity");
        if (page.provider !== "av" && !privateRecord(work)) {
          gaps.set(work.workKey, info(work, "missing"));
        }
      }
    }
  }
  // Keep only CSV rows across pages. Never restore a suppressed duplicate.
  const source = selection
    ? [{ items: selection, provider: "" }]
    : pages(options, grouped && missingOnly);
  for await (const page of source) {
    signal.throwIfAborted();
    for (const item of page.items) {
      const key = grouped ? item.workKey : item.id;
      if (!key) throw new Error("Missing catalog identity");
      if (rows.has(key) && !rows.get(key)) continue;
      if (page.provider === "av" || privateRecord(item)) {
        rows.set(key, undefined);
      } else {
        rows.set(key, grouped ? workRow(item, gaps.get(key)) : fileRow(item));
      }
    }
  }
  signal.throwIfAborted();
  const parts = ["\uFEFF", line(grouped ? workHeader : fileHeader)];
  for (const row of rows.values()) if (row) parts.push(row);
  const count = parts.length - 2;
  return {
    blob: new Blob(parts, { type: "text/csv;charset=utf-8" }),
    count,
    skipped: rows.size - count,
  };
}
