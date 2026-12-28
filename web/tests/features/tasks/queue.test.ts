import { expect, test } from "vitest";
import { mergeJobs, bucket, jobDuration } from "../../../src/features/tasks/queue";
import type { Row } from "../../../src/features/tasks/queue";

test("merged queue pages prefer the first control and keep unaddressable records", () => {
  const first: Row = {
    kind: "metadata",
    status: "running",
    control: "token",
    updated: "",
    source: "",
    detail: "",
    failures: 0,
    retry_at: null,
    progress: null,
    elapsed: null,
    total: null,
  };
  const other: Row = { ...first, kind: "subtitle", control: "sub" };
  const log = { ...first, control: null };
  const rows = mergeJobs("metadata", [
    [first, other, log],
    [{ ...first, status: "queued" }, log],
  ]);
  expect(rows).toEqual([first, log, log]);
});
test("completed and unfamiliar statuses remain visible in distinct groups", () => {
  expect(bucket("completed")).toBe("done");
  expect(bucket("failed")).toBe("attention");
  expect(bucket("cancelled")).toBe("cancelled");
});

test("long job times show minutes and seconds", () => {
  expect(jobDuration(20.1)).toBe("20 秒");
  expect(jobDuration(120)).toBe("2 分钟");
  expect(jobDuration(3047)).toBe("50 分 47 秒");
});
