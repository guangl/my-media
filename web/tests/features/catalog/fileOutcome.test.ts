import { expect, it, vi } from "vitest";
import {
  deletionSources,
  fileOutcome,
  matchesDeletion,
  matchesRename,
  validSelection,
  verifiedDeletion,
} from "../../../src/features/catalog/fileOutcome";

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

const first = { id: "one", revision: "3", path: "/A/01.mkv", series: "Blue", workKey: "blue" };
const second = { ...first, id: "two", path: "/B/01.mkv" };
const video = { item: first.id, path: first.path };
const other = { item: second.id, path: second.path };
const plan = {
  action: "delete",
  token: "11111111-1111-4111-8111-111111111111",
  files: [video, { path: "/A/Subs/01.zh.srt", item: null }],
};
const selected = new Map([[first.id, first]]);

it("checks the batch size, revisions, unique selections and full paths", () => {
  expect(validSelection([first, second])).toBe(true);
  for (const rows of [
    [],
    [first, first],
    [{ ...first, path: "" }],
    [{ ...first, revision: "9007199254740993" }],
    Array.from({ length: 101 }, (_, i) => ({ ...first, id: String(i) })),
  ]) {
    expect(validSelection(rows)).toBe(false);
  }
});

it("rejects unexpected videos, unrelated attachments and changed source IDs", () => {
  expect(matchesDeletion(plan, selected)).toBe(true);
  expect(matchesDeletion(plan, undefined)).toBe(false);
  expect(matchesDeletion(plan, new Map())).toBe(false);
  for (const files of [
    [video, other],
    [video, video],
    [video, { path: second.path }],
    [video, { path: "/B/01.srt" }],
    [video, { path: "/A/010.nfo" }],
    [{ ...video, item: "two" }],
    [other],
    [],
  ]) {
    expect(matchesDeletion({ ...plan, files }, selected)).toBe(false);
  }
  expect(matchesDeletion({ ...plan, token: "" }, selected)).toBe(false);
  expect(matchesDeletion(plan, new Map([...selected, [second.id, second]]))).toBe(false);
});

it("resolves overlapping selections once while checking every original revision", async () => {
  const versions = vi.fn(async () => [first, second]);
  const episodes = vi.fn(async () => ({ items: [first, second], next: "" }));
  for (const scope of ["episode", "work"]) {
    const rows = await deletionSources([first, second], scope, versions, episodes);
    expect([...rows.values()]).toEqual([first, second]);
  }
  expect(versions).toHaveBeenCalledExactlyOnceWith(first.id);
  expect(episodes).toHaveBeenCalledExactlyOnceWith(first.series, "");
  await expect(
    deletionSources([first, { ...second, revision: "4" }], "work", versions, episodes),
  ).rejects.toThrow("已变化");
});

it("does not expand a work selection that has lost its grouping key", async () => {
  const episodes = vi.fn(async () => ({ items: [first], next: "" }));
  await expect(
    deletionSources([{ ...first, workKey: "" }], "work", async () => [], episodes),
  ).rejects.toThrow("无法确认删除范围");
  expect(episodes).not.toHaveBeenCalled();
});

it("checks undo against the original outputs and requires a matching deletion receipt", () => {
  const targets = plan.files.map((f) => f.path);
  expect(matchesDeletion(plan, undefined, targets)).toBe(true);
  expect(matchesDeletion(plan, undefined, [first.path, first.path])).toBe(false);
  expect(matchesDeletion(plan, undefined, [first.path, second.path])).toBe(false);
  expect(verifiedDeletion(plan, { completed: 2, verifiedDelete: plan.token })).toBe(true);
  for (const result of [
    null,
    { completed: 2 },
    { completed: 1, verifiedDelete: plan.token },
    { completed: 2, verifiedDelete: "other" },
  ]) {
    expect(verifiedDeletion(plan, result)).toBe(false);
  }
  expect(
    fileOutcome(plan.token, [{ id: plan.token, action: "delete", status: "done", count: 2 }]),
  ).toContain("未核实");
});

it("reads all pages and respects the detail group and manual version membership", async () => {
  const versions = async () => [first, second];
  const episodes = async (_series: string, after: string) =>
    after
      ? { items: [second], next: "" }
      : { items: [first, { ...second, id: "remake", workKey: "another" }], next: "page2" };
  for (const scope of ["work", "episode", "version"]) {
    const rows = await deletionSources([first], scope, versions, episodes);
    expect([...rows.keys()]).toEqual(scope === "version" ? ["one"] : ["one", "two"]);
  }
  await expect(deletionSources([first], "episode", async () => [second], episodes)).rejects.toThrow(
    "已变化",
  );
  await expect(
    deletionSources([first], "work", versions, async () => ({ items: [first], next: "repeat" })),
  ).rejects.toThrow("分页异常");
});

it("requires explicit permission and a matching count for subscription removal", () => {
  const linked = { ...plan, subscriptions: ["电视剧 · 蓝海 · 第 2 季"] };
  expect(matchesDeletion(linked, selected)).toBe(false);
  expect(matchesDeletion(linked, selected, undefined, true)).toBe(true);
  expect(
    matchesDeletion(
      linked,
      undefined,
      plan.files.map((f) => f.path),
      true,
    ),
  ).toBe(false);
  const receipt = { completed: 2, verifiedDelete: linked.token };
  expect(verifiedDeletion(linked, receipt)).toBe(false);
  expect(verifiedDeletion(linked, { ...receipt, deletedSubscriptions: 1 })).toBe(true);
});

it("only confirms a rename of selected files inside each original directory", () => {
  const selection = [
    { id: "a", path: "/one/a.mp4", revision: "1" },
    { id: "b", path: "/two/b.mp4", revision: "1" },
  ];
  const file = { item: "a", path: "/one/a.mp4", target: "/one/Title.mp4" };
  const sub = { path: "/one/Subs/a.zh.srt", target: "/one/Subs/Title.zh.srt" };
  const plan = { token: "plan", action: "move", files: [file, sub] };
  expect(matchesRename(plan, selection)).toBe(true);
  expect(matchesRename({ ...plan, files: [sub] }, selection)).toBe(false);
  for (const entry of [
    { ...file, item: "b" },
    { ...file, target: "/two/Title.mp4" },
    { ...file, target: "/one/../Title.mp4" },
    { ...file, target: file.path },
  ]) {
    expect(matchesRename({ ...plan, files: [entry] }, selection)).toBe(false);
  }
  expect(matchesRename({ ...plan, files: [file, file] }, selection)).toBe(false);
  expect(matchesRename({ ...plan, action: "delete" }, selection)).toBe(false);
});
