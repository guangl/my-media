import { expect, test } from "vitest";
import { issueRows, reviewChecks } from "../../../src/features/quality/deepChecks";
import type { DeepCheck } from "../../../src/features/quality/deepChecks";

const ready: DeepCheck = {
  id: "ok",
  path: "/影片/正片.mkv",
  status: "done",
  due: "2026-11-20T00:00:00Z",
  stale: false,
  findings: [],
};
const failed: DeepCheck = { ...ready, id: "failed", path: "/剧/abc.mkv", status: "failed" };
const stale: DeepCheck = {
  ...failed,
  id: "changed",
  path: "/影片/已替换.mkv",
  stale: true,
  findings: [{ kind: "旧版音轨", at: 20 }],
};
const suspect: DeepCheck = {
  ...ready,
  id: "suspect",
  path: "/影片/ABC.mkv",
  findings: [
    { kind: "黑屏", at: 0 },
    { kind: "音轨", at: 8, offsetMs: 250 },
    { kind: "黑屏", at: 20.47 },
  ],
};
const checks: DeepCheck[] = [
  stale,
  ready,
  failed,
  { ...ready, id: "waiting", status: "queued" },
  suspect,
];

test("limits the issue export to reviewable files and never exposes superseded findings", () => {
  const { rows, issues, kinds } = reviewChecks(checks, "all", "");
  expect(rows.map((row) => row.id)).toEqual(["changed", "ok", "failed", "waiting", "suspect"]);
  expect(kinds).toEqual(["黑屏", "音轨"]);
  expect(reviewChecks(checks, "review", "").rows).toEqual(issues);
  expect([...issueRows(issues)].slice(1)).toEqual([
    [stale.path, "文件已变化", ready.due, "", "", ""],
    [failed.path, "未能完成检查", ready.due, "", "", ""],
    [suspect.path, "已检查", ready.due, "黑屏", "0.0 秒", ""],
    [suspect.path, "已检查", ready.due, "音轨", "音轨延后250 毫秒", ""],
    [suspect.path, "已检查", ready.due, "黑屏", "20.5 秒", ""],
  ]);
});

test("intersects path, state and finding filters without counting a changed file as failed", () => {
  expect(reviewChecks(checks, "all", " AbC ").rows.map((row) => row.id)).toEqual([
    "failed",
    "suspect",
  ]);
  expect(reviewChecks(checks, "failed", "").rows.map((row) => row.id)).toEqual(["failed"]);
  expect(reviewChecks(checks, "stale", "").rows.map((row) => row.id)).toEqual(["changed"]);
  expect(reviewChecks(checks, "findings", "").rows.map((row) => row.id)).toEqual(["suspect"]);
  expect(reviewChecks(checks, "kind:音轨", "/剧").issues).toHaveLength(0);
  expect(reviewChecks(checks, "kind:黑屏", "abc").issues[0].findings).toEqual([
    suspect.findings[0],
    suspect.findings[2],
  ]);
});

test("keeps the original 500-point warning when filtering down to one matching finding", () => {
  const many = {
    ...suspect,
    findings: [...Array(499).fill(suspect.findings[0]), { kind: "封装", at: 1, byteOffset: 0 }],
  };
  const filtered = reviewChecks([many], "kind:封装", "");
  expect(filtered.issues[0].limited).toBe(true);
  expect([...issueRows(filtered.issues)].slice(1)).toEqual([
    [suspect.path, "已检查", ready.due, "封装", "字节偏移 0", "仅保留前 500 个时间点"],
  ]);
});

test("a poll that removes a selected finding leaves its filter in place with no exportable rows", () => {
  expect(reviewChecks([ready, stale], "kind:黑屏", "")).toEqual({
    rows: [],
    issues: [],
    kinds: ["黑屏"],
  });
});
