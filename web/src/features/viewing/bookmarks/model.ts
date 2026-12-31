import type { Bookmark } from "../../../gen/mymedia/v1/system_pb";
import { formatTime } from "../shared/format";

export type Mark = Pick<
  Bookmark,
  "id" | "itemId" | "title" | "revision" | "start" | "end" | "name" | "note"
>;

export type Kind = "all" | "point" | "clip";

export function markTime(mark: Mark) {
  function display(value: number) {
    const milliseconds = Math.round(value * 1000);
    const fraction = milliseconds % 1000;
    return (
      formatTime(Math.floor(milliseconds / 1000)) +
      (fraction ? "." + String(fraction).padStart(3, "0") : "")
    );
  }
  return mark.end ? display(mark.start) + " – " + display(mark.end) : display(mark.start);
}

export function filterMarks(marks: Mark[], kind: Kind, search: string) {
  const query = search.trim().toLowerCase();
  return marks.filter(
    (mark) =>
      (kind === "all" || kind === (mark.end ? "clip" : "point")) &&
      [mark.title, mark.name, mark.note].some((text) => text.toLowerCase().includes(query)),
  );
}

export function newMark(id: string, itemId: string, title: string, start = 0): Mark {
  return { id, itemId, title, start, end: 0, name: "", note: "", revision: 0 };
}

export function draftFor(mark: Mark) {
  return {
    start: String(mark.start),
    end: mark.end ? String(mark.end) : "",
    name: mark.name,
    note: mark.note,
  };
}

// A single number is elapsed seconds. Only clock notation constrains seconds and minutes.
function position(text: string) {
  const parts = text.trim().replaceAll("：", ":").split(":");
  if (parts.length > 3 || !/^\d+(?:\.\d+)?$/.test(parts.at(-1)!)) return NaN;
  let value = 0;
  for (const [index, part] of parts.entries()) {
    if (index < parts.length - 1 && !/^\d+$/.test(part)) return NaN;
    if (index > 0 && Number(part) >= 60) return NaN;
    value = value * 60 + Number(part);
  }
  return value <= Number.MAX_SAFE_INTEGER ? value : NaN;
}

export function validateMark(mark: Mark, draft: ReturnType<typeof draftFor>) {
  const { name, note } = draft;
  // Editing a note must not round an existing subsecond position.
  const start = draft.start === String(mark.start) ? mark.start : position(draft.start);
  const end = !draft.end.trim()
    ? 0
    : draft.end === String(mark.end)
      ? mark.end
      : position(draft.end);
  const errors: Partial<Record<keyof typeof draft, string>> = {};
  if (!Number.isFinite(start) || start < 0) errors.start = "请输入有效的开始时间";
  if (!Number.isFinite(end)) errors.end = "请输入有效的结束时间";
  else if (draft.end.trim() && end <= start) errors.end = "结束时间须晚于开始时间";
  if (name.includes("\0") || [...name].length > 120) errors.name = "请检查名称，最多 120 个字符";
  if (note.includes("\0") || [...note].length > 2000) errors.note = "请检查备注，最多 2000 个字符";
  const value = Object.keys(errors).length ? undefined : { ...mark, start, end, name, note };
  return { errors, value };
}
