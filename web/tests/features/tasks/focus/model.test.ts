import { expect, test } from "vitest";
import {
  activePages,
  canSelect,
  focusQueue,
  selectionCurrent,
  sharedActions,
} from "../../../../src/features/tasks/focus/model";
import type { Target } from "../../../../src/features/tasks/focus/model";
import { mergeJobs } from "../../../../src/features/tasks/queue";

function job(control: string, status = "failed"): Target {
  return {
    kind: "subtitle",
    updated: "2026-01-01T00:00:00Z",
    control,
    status,
    source: control + ".mkv",
    detail: "",
    failures: 0,
    retry_at: null,
    progress: null,
    total: null,
    elapsed: null,
  };
}

test("server totals remain per group and the focused group stays accessible after the last failure clears", () => {
  const queued = job("q", "queued");
  const failed = { ...job("bad"), available: 213 };
  const result = focusQueue(
    [queued, failed, { ...job("other", "interrupted"), available: 213 }],
    "attention",
  );
  expect(result.options).toEqual([
    { value: "all", label: "全部" },
    { value: "queued", label: "等待中 1" },
    { value: "attention", label: "需要处理 213" },
  ]);
  expect(result.sections).toHaveLength(1);
  expect(result.sections[0].items).toHaveLength(2);
  expect(result.selectable).toEqual([failed]);
  const empty = focusQueue([queued], "attention");
  expect(empty.options.at(-1)).toEqual({ value: "attention", label: "需要处理 0" });
  expect(empty.sections).toEqual([]);
  expect(empty.failed).toEqual([]);
});

test("failed-only batches exclude non-failures, unsupported controls, completed jobs, and file operations", () => {
  const bad = job("bad");
  const cancelled = job("cancel", "cancelled");
  const rows = [
    bad,
    { ...job("no-control"), control: null },
    { ...job("file"), kind: "file" as const },
    job("", "failed"),
    job("interrupted", "interrupted"),
    job("unknown", "other"),
    job("finished", "completed"),
    job("done", "done"),
    cancelled,
  ];
  const all = focusQueue(rows, "all");
  expect(all.failed).toEqual([bad]);
  expect(all.selectable).toEqual([bad, cancelled]);
  expect(focusQueue(rows, "cancelled").failed).toEqual([]);
  expect(focusQueue(rows, "done").sections[0].total).toBe(2);
  expect(rows.filter(canSelect)).toEqual([bad, cancelled]);
});

test("only the first 100 distinct loaded failures are selected in display order", () => {
  const rows = Array.from({ length: 121 }, (_, i) => job(String(i)));
  const merged = mergeJobs("subtitle", [rows.slice(0, 100), rows.slice(99)]);
  const { failed, selectable } = focusQueue(merged, "attention");
  expect(failed).toEqual(rows.slice(0, 100));
  expect(selectionCurrent(selectable, failed)).toBe(true);
  expect(selectionCurrent(selectable, rows)).toBe(false);
});

test("old pages stop contributing when the group disappears or shrinks on refresh", () => {
  const pages = [
    { group: "attention", offset: 100 },
    { group: "attention", offset: 200 },
    { group: "done", offset: 100 },
  ];
  const failed = { ...job("first"), available: 200 };
  expect(activePages([failed], pages)).toEqual([pages[0]]);
  expect(activePages([], pages)).toEqual([]);
  const after = { ...failed, available: 1 };
  const { selectable } = focusQueue([after, job("removed")], "attention");
  expect(selectable).toEqual([after]);
});

test("a hidden, reassigned, duplicate or changed control invalidates the entire selection", () => {
  const first = job("a");
  const second = job("b");
  const selected = [first, second];
  expect(selectionCurrent(selected, [])).toBe(false);
  expect(selectionCurrent(selected, [first, first])).toBe(false);
  expect(selectionCurrent([first], selected)).toBe(false);
  for (const change of [
    { control: "rotated" },
    { status: "cancelled" },
    { source: "replacement.mkv" },
    { kind: "deep" as const },
  ]) {
    expect(selectionCurrent([first, { ...second, ...change }], selected)).toBe(false);
  }
  expect(selectionCurrent([{ ...second, progress: 50 }, first], selected)).toBe(true);
});

test("only actions applying to every selected status are offered", () => {
  const running = job("r", "running");
  const paused = job("p", "paused");
  const queued = job("q", "queued");
  expect(sharedActions([])).toEqual([]);
  expect(sharedActions([job("bad"), running])).toEqual([]);
  expect(sharedActions([running, queued]).map(([action]) => action)).toEqual(["pause", "cancel"]);
  expect(sharedActions([running, paused]).map(([action]) => action)).toEqual(["cancel"]);
  expect(sharedActions([job("bad")]).map(([action]) => action)).toEqual(["retry"]);
});

test("focus and failure reason narrow batch controls without losing the server pagination total", () => {
  const failed = { ...job("a"), detail: "解码失败", available: 120 };
  const other = { ...job("b"), detail: "读取失败" };
  const queued = { ...job("c", "queued"), detail: failed.detail };
  const view = focusQueue([failed, other, queued], "all", failed.detail);
  expect(view.sections).toEqual([
    { key: "attention", title: "筛选结果", total: 120, items: [failed] },
  ]);
  expect(view.selectable).toEqual([failed]);
  expect(selectionCurrent(view.selectable, [other])).toBe(false);
  expect(focusQueue([failed, queued], "queued", failed.detail).selectable).toEqual([queued]);
  const refreshed = focusQueue([queued], "all", failed.detail);
  expect(refreshed.sections[0].items).toEqual([]);
  expect(refreshed.failures.options).toEqual([{ label: "0 项 · 解码失败", value: failed.detail }]);
});
