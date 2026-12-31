import { failureSummary } from "../failures/model";
import type { Row } from "../queue";
import { actions, bucket, groups } from "../queue";

export type Focus = "all" | (typeof groups)[number][0];
export type Target = Row & { control: string };
export type Page = { group: string; offset: number };

export const batchLimit = 100;
export const pageSize = 100;

export function canSelect(row: Row): row is Target {
  return (
    row.kind !== "file" &&
    !!row.control &&
    actions.some(([, , statuses]) => statuses.some((status) => row.status === status))
  );
}

// Polling the first page may remove a group or shrink it below a loaded offset.
export function activePages(rows: Row[], pages: Page[]) {
  return pages.filter(({ group, offset }) => {
    const first = rows.find((row) => bucket(row.status) === group);
    return offset < (first?.available ?? 0);
  });
}

export function focusQueue(rows: Row[], focus: Focus, reason = "") {
  const options: { value: Focus; label: string }[] = [{ value: "all", label: "全部" }];
  const sections = [];
  for (const [key, title] of groups) {
    const items = rows.filter((row) => bucket(row.status) === key);
    // available is the server count for the entire group, repeated on every page.
    const count = items[0]?.available ?? items.length;
    if (count || key === focus) options.push({ value: key, label: title + " " + count });
    if (count && (focus === "all" || focus === key))
      sections.push({ key, title, total: count, items: items.slice(0, count) });
  }
  const attention = sections.find((section) => section.key === "attention");
  const failures = failureSummary(
    attention?.items ?? [],
    focus === "all" || focus === "attention" ? reason : "",
  );
  const visible = failures.matches
    ? [
        {
          key: "attention" as const,
          title: "筛选结果",
          items: failures.matches,
          total: attention?.total ?? 0,
        },
      ]
    : sections;
  const selectable = visible.flatMap(({ items }) => items.filter(canSelect));
  const failed = selectable.filter((row) => row.status === "failed").slice(0, batchLimit);
  return { options, sections: visible, selectable, failed, failures };
}

export function sharedActions(selected: Target[]) {
  if (!selected.length) return [];
  return actions.filter(([, , statuses]) =>
    selected.every((row) => statuses.some((status) => row.status === status)),
  );
}

// A changed status invalidates the selection even when both statuses support retry.
export function selectionCurrent(choices: Target[], selected: Target[]) {
  if (!selected.length || selected.length > batchLimit) return false;
  if (new Set(selected.map((row) => row.control)).size !== selected.length) return false;
  const byControl = new Map(choices.map((row) => [row.control, row]));
  return selected.every(({ control, status, kind, source }) => {
    const row = byControl.get(control);
    return row?.status === status && row.kind === kind && row.source === source;
  });
}
