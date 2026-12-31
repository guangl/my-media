// Only offer combinations supported by the Catalog RPC on both files and works.
export const fields = [
  {
    key: "watch",
    label: "观看状态",
    values: { new: "未观看", progress: "观看中", watched: "已观看" },
  },
  { key: "favorite", label: "作品收藏", values: { yes: "已收藏", no: "未收藏" } },
  {
    key: "resolution",
    label: "分辨率",
    values: { "4k": "4K 及以上", "1080p": "1080p", "720p": "720p", sd: "标清" },
  },
  { key: "hdr", label: "动态范围", values: { yes: "HDR", no: "非 HDR" } },
  { key: "versions", label: "文件版本", values: { yes: "多版本", no: "单版本" } },
  { key: "sidecar", label: "外挂字幕", values: { yes: "有外挂字幕", no: "无外挂字幕" } },
  { key: "mandarin", label: "普通话音轨", values: { yes: "有普通话音轨", no: "无普通话音轨" } },
  { key: "status", label: "播出状态", values: { ended: "已完结", ongoing: "连载中" } },
] as const;

type Field = (typeof fields)[number]["key"];
export type Criteria = Partial<Record<Field, string>>;

export function validCriteria(value: unknown): value is Criteria {
  return (
    !!value &&
    typeof value === "object" &&
    !Array.isArray(value) &&
    Object.entries(value).every(([key, option]) => {
      const field = fields.find((f) => f.key === key);
      return !!field && typeof option === "string" && Object.hasOwn(field.values, option);
    })
  );
}

export function activeCriteria(criteria: Criteria) {
  return fields.flatMap(({ key, values }) => {
    const value = criteria[key];
    const label = Object.entries(values).find(([option]) => option === value)?.[1];
    return value && label ? [{ key, label, value }] : [];
  });
}

export function updateCriterion(current: Criteria, key: Field, value: string | null) {
  const next = { ...current };
  if (value) next[key] = value;
  else delete next[key];
  return next;
}
