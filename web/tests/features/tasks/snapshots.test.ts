import { it, expect } from "vitest";
import { mergeSnapshot, updateSelection } from "../../../src/features/tasks/snapshots";
import { create } from "@bufbuild/protobuf";
import { TaskSchema } from "../../../src/gen/mymedia/v1/system_pb";
it("keeps unchanged rows and rejects a late running event", () => {
  const row = create(TaskSchema, {
    id: "a",
    status: "completed",
    updated: "2026-12-14 11:00:00.000123+08",
  });
  const stale = { ...row, status: "running", updated: "2026-12-14 11:00:00.000122+08" };
  expect(mergeSnapshot([row], [stale])[0]).toBe(row);
  expect(mergeSnapshot([row], [{ ...row }])[0]).toBe(row);
  expect(mergeSnapshot([row], [])).toEqual([]);
});

it("applies a priority change from a deduplicated scan", () => {
  const row = create(TaskSchema, { id: "a", priority: 1, updated: "2026-12-14 10:00:00+08" });
  expect(mergeSnapshot([row], [{ ...row, priority: 5 }])[0].priority).toBe(5);
});

it("accepts the reconnect snapshot when the database timezone changes within a millisecond", () => {
  const running = create(TaskSchema, {
    id: "a",
    status: "running",
    updated: "2026-12-14 11:00:00.000123+08",
  });
  const completed = { ...running, status: "completed", updated: "2026-12-14 03:00:00.000124+00" };
  expect(mergeSnapshot([running], [completed])[0]).toBe(completed);
  expect(mergeSnapshot([completed], [running])[0]).toBe(completed);
});

it("refreshes joined library fields without a scan timestamp change", () => {
  const row = create(TaskSchema, { id: "a", library: "电影", updated: "2026-12-14 10:00:00+08" });
  const renamed = { ...row, library: "家庭电影", totalRoots: 2 };
  expect(mergeSnapshot([row], [renamed])[0]).toBe(renamed);
});

it("accepts completion at the same timestamp and ignores late running progress", () => {
  const running = create(TaskSchema, {
    id: "a",
    status: "running",
    updated: "2026-12-14 10:00:00+08",
  });
  const completed = { ...running, status: "completed", files: 42 };
  expect(mergeSnapshot([running], [completed])[0]).toBe(completed);
  expect(mergeSnapshot([completed], [running])[0]).toBe(completed);
});

it("allows a newer retry after failure across a second boundary", () => {
  const failed = create(TaskSchema, {
    id: "a",
    status: "failed",
    updated: "2026-12-14 10:00:00.999999+08",
  });
  const retry = { ...failed, status: "queued", updated: "2026-12-14 10:00:01+08" };
  expect(mergeSnapshot([failed], [retry])[0]).toBe(retry);
});

it("only clears submitted tasks when a batch finishes after another selection", () => {
  const submitted = ["a", "b"];
  const current = ["b", "new"];
  expect(updateSelection(current, submitted, false)).toEqual(["new"]);
  expect(current).toEqual(["b", "new"]);
});

it("preserves hidden choices when selecting and clearing a filtered task list", () => {
  const visible = ["a", "b"];
  const all = updateSelection(["hidden", "a"], visible, true);
  expect(all).toEqual(["hidden", "a", "b"]);
  expect(updateSelection(all, visible, false)).toEqual(["hidden"]);
});

it("skips identical snapshots but respects reordered tasks", () => {
  const first = create(TaskSchema, { id: "a", status: "running" });
  const second = create(TaskSchema, { id: "b", status: "queued" });
  const previous = [first, second];
  expect(mergeSnapshot(previous, [{ ...first }, { ...second }])).toBe(previous);
  expect(mergeSnapshot(previous, [second, first])).toEqual([second, first]);
});
