import { expect, it } from "vitest";
import { fileOutcome } from "./fileOutcome";

it("matches the submitted plan even when a later job has stopped", () => {
  const result = fileOutcome("submitted", [
    { id: "newer", status: "stopped", count: 1 },
    { id: "submitted", status: "done", count: 3 },
  ]);
  expect(result).toContain("已完成，共处理 3 个文件");
});

it("does not assume an absent plan failed or succeeded", () => {
  expect(fileOutcome("submitted", [{ id: "other", status: "done", count: 1 }])).toContain(
    "无法确认",
  );
  expect(fileOutcome("submitted", [])).toContain("切勿直接重试");
});

it("reports in-flight execution and partial operations separately", () => {
  expect(fileOutcome("id", [{ id: "id", status: "running", count: 1 }])).toContain("仍在执行");
  for (const status of ["stopped", "interrupted"] as const) {
    const result = fileOutcome("id", [{ id: "id", status, count: 2 }]);
    expect(result).toContain("已处理 2 个文件");
    expect(result).toContain("核对磁盘");
  }
});
