export const captionOptions = [
  { value: "track", label: "可切换中文" },
  { value: "hard", label: "仅中文硬字幕" },
  { value: "no", label: "缺中文字幕" },
  { value: "unknown", label: "尚未检出中文" },
];

export const fileSortOptions = [
  { value: "pinyin_asc", label: "名称 · 升序" },
  { value: "pinyin_desc", label: "名称 · 降序" },
  { value: "added_desc", label: "入库时间 · 最新" },
  { value: "added_asc", label: "入库时间 · 最早" },
  { value: "filmed_desc", label: "拍摄时间 · 最新" },
  { value: "filmed_asc", label: "拍摄时间 · 最早" },
];

export type CatalogFilterValues = {
  query: string;
  caption: string;
  missingOnly: boolean;
  sort: string;
};

export function catalogFilters(
  input: Partial<CatalogFilterValues>,
  grouped: boolean,
  local: boolean,
): CatalogFilterValues {
  return {
    query: input.query?.trim() ?? "",
    caption: local ? "" : (captionOptions.find((c) => c.value === input.caption)?.value ?? ""),
    missingOnly: grouped && input.missingOnly === true,
    sort: grouped
      ? ""
      : (fileSortOptions.find((s) => s.value === input.sort)?.value ?? "pinyin_asc"),
  };
}

export function filterSummary(filters: CatalogFilterValues) {
  return (
    [
      filters.query && "“" + filters.query + "”",
      filters.missingOnly && "缺集",
      captionOptions.find((c) => c.value === filters.caption)?.label,
      fileSortOptions.find((s) => s.value === filters.sort)?.label,
    ]
      .filter(Boolean)
      .join(" · ") || "全部作品"
  );
}
