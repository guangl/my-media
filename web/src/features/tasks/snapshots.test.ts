import { it, expect } from "vitest";
import { mergeSnapshot } from "./snapshots";
import { create } from "@bufbuild/protobuf";
import { TaskSchema } from "../../gen/mymedia/v1/system_pb";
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
