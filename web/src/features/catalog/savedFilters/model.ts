import { activeCriteria, validCriteria } from "../criteria/model";
import type { Criteria } from "../criteria/model";
import { localOnly } from "../../libraries/options";

export const captions = [
  { value: "track", label: "可切换中文" },
  { value: "hard", label: "仅中文硬字幕" },
  { value: "no", label: "缺中文字幕" },
  { value: "unknown", label: "尚未检出中文" },
];

const fileSorts = [
  { value: "pinyin_asc", label: "名称 · 升序" },
  { value: "pinyin_desc", label: "名称 · 降序" },
  { value: "added_desc", label: "入库时间 · 最新" },
  { value: "added_asc", label: "入库时间 · 最早" },
  { value: "filmed_desc", label: "拍摄时间 · 最新" },
  { value: "filmed_asc", label: "拍摄时间 · 最早" },
  { value: "size_desc", label: "文件最大" },
  { value: "duration_desc", label: "时长最长" },
  { value: "rating_desc", label: "评分最高" },
];
const episodeSorts = [{ value: "episode_asc", label: "集数顺序" }, ...fileSorts];

export type Filters = {
  query: string;
  caption: string;
  missingOnly: boolean;
  sort: string;
  criteria?: Criteria;
};
export type SavedFilter = Filters & { name: string };
export const nameLimit = 48;

// Episode filters follow the current work and season, without saving navigation targets.
export function filterScope(lib: { id: string; kind: string }, grouped: boolean, work: boolean) {
  const view = grouped ? "作品" : work ? "分集" : "文件";
  return {
    key: "mymedia:filters:v1:" + lib.id + ":" + lib.kind + ":" + view,
    view,
    local: localOnly(lib.kind),
    sorts: work ? episodeSorts : fileSorts,
  };
}
export type Scope = ReturnType<typeof filterScope>;

export function catalogFilters(input: Partial<Filters>, scope: Scope): Filters {
  return {
    query: input.query?.trim() ?? "",
    caption: scope.local
      ? ""
      : (captions.find((option) => option.value === input.caption)?.value ?? ""),
    missingOnly: scope.view === "作品" && input.missingOnly === true,
    sort:
      scope.view === "作品"
        ? ""
        : (scope.sorts.find((option) => option.value === input.sort) ?? scope.sorts[0]).value,
    ...(!scope.local && validCriteria(input.criteria) && { criteria: input.criteria }),
  };
}

export function describe(filters: Filters) {
  return (
    [
      filters.query && "「" + filters.query + "」",
      filters.missingOnly && "缺集",
      ...activeCriteria(filters.criteria ?? {}).map((entry) => entry.label),
      captions.find((item) => item.value === filters.caption)?.label,
      episodeSorts.find((item) => item.value === filters.sort)?.label,
    ]
      .filter(Boolean)
      .join(" · ") || "全部作品"
  );
}

export function readFilters(scope: Scope): SavedFilter[] | undefined {
  let raw;
  try {
    raw = localStorage.getItem(scope.key);
  } catch {
    return undefined;
  }
  if (!raw) return [];
  let rows: unknown;
  try {
    rows = JSON.parse(raw);
  } catch {
    return [];
  }
  if (!Array.isArray(rows)) return [];
  const presets = new Map<string, SavedFilter>();
  for (const row of rows) {
    if (!row || typeof row !== "object") continue;
    const { name, query, caption, sort, missingOnly, criteria } = row;
    if (
      typeof name !== "string" ||
      !name.trim() ||
      name.length > nameLimit ||
      typeof query !== "string" ||
      /[\r\n\0]/.test(query) ||
      (caption !== "" && (scope.local || !captions.some((item) => item.value === caption))) ||
      (criteria !== undefined && (scope.local || !validCriteria(criteria))) ||
      typeof missingOnly !== "boolean" ||
      (missingOnly && scope.view !== "作品") ||
      (scope.view === "作品" ? sort !== "" : !scope.sorts.some((item) => item.value === sort))
    )
      continue;
    presets.set(name.trim(), {
      name: name.trim(),
      query: query.trim(),
      caption,
      sort,
      missingOnly,
      ...(criteria && { criteria }),
    });
  }
  return Array.from(presets.values());
}

export function writeFilters(scope: Scope, presets: SavedFilter[]) {
  try {
    if (presets.length) localStorage.setItem(scope.key, JSON.stringify(presets));
    else localStorage.removeItem(scope.key);
    return true;
  } catch {
    return false;
  }
}

// Re-read before editing so another tab's changes survive. Only the explicit
// update action may replace an existing name.
export function updateFilters(scope: Scope, name: string, filters?: Filters, replace = false) {
  const latest = readFilters(scope);
  if (!latest) return;
  const remaining = latest.filter((filter) => filter.name !== name);
  if (filters && !replace && remaining.length !== latest.length) {
    return { saved: latest, changed: false };
  }
  const saved = filters ? [{ name, ...filters }, ...remaining] : remaining;
  if (writeFilters(scope, saved)) return { saved, changed: true };
}
