import { expect, it } from "vitest";
import { failureSummary } from "../../../../src/features/tasks/failures/model";
import { mergeJobs } from "../../../../src/features/tasks/queue";
import type { Row } from "../../../../src/features/tasks/queue";

function task(detail: string, control: string | null = null): Row {
  return {
    kind: "subtitle",
    status: "failed",
    detail,
    control,
    source: "",
    updated: "",
    failures: 1,
    retry_at: null,
    progress: null,
    elapsed: null,
    total: null,
  };
}

it("仅统计当前类型中已加载且去重的失败，忽略中断、取消和自动重试", () => {
  const first = { ...task(" 错误 A ", "a"), available: 750 };
  const rows = mergeJobs("subtitle", [
    [
      first,
      { ...task("错误 B"), kind: "deep" },
      { ...task("错误 B"), status: "cancelled" },
      { ...task("错误 B"), status: "interrupted" },
      { ...task("错误 B"), status: "queued", retry_at: "2027-01-01" },
      task("错误 B", "b"),
    ],
    [first, task("错误 B"), task("错误 C")],
  ]);
  const summary = failureSummary(rows, "");
  expect(summary.matches).toBeUndefined();
  expect(summary.count).toBe(4);
  expect(summary.options.map((o) => o.label)).toEqual([
    "2 项 · 错误 B",
    "1 项 · 错误 A",
    "1 项 · 错误 C",
  ]);
  expect(failureSummary(rows, "错误 B").matches).toEqual([rows[4], rows[5]]);
});

it.each([
  ["画面核查", "1/6", "5/6"],
  ["翻译和校对字幕", "30/500", "100/240"],
  ["本地音轨转写", "23%", "95%"],
])("忽略%s阶段进度，保留原始细节、阶段和错误码", (stage, a, b) => {
  const first = task(stage + " " + a + " · 服务异常 502");
  const second = task(stage + " " + b + " · 服务异常 502");
  const rows = [first, second, task(stage + " · 服务异常 503"), task("写入 · 服务异常 502")];
  const summary = failureSummary(rows, stage + " · 服务异常 502");
  expect(summary.matches).toEqual([first, second]);
  expect(first.detail).toContain(a);
  expect(summary.options[0].label).toBe("2 项 · " + stage + " · 服务异常 502");
});

it("其他任务保留数字，缺少说明也能筛选，最后一项恢复后保留空结果", () => {
  const message = "画面核查 1/2 · 连接超时";
  const rows = [{ ...task(message), kind: "metadata" as const }, task(" ")];
  expect(failureSummary(rows, message).matches).toEqual([rows[0]]);
  expect(failureSummary(rows, "未提供失败原因").matches).toEqual([rows[1]]);
  const summary = failureSummary([], message);
  expect(summary.count).toBe(0);
  expect(summary.matches).toEqual([]);
  expect(summary.options).toEqual([{ value: message, label: "0 项 · " + message }]);
});
