import { create } from "@bufbuild/protobuf";
import { expect, test, vi } from "vitest";
import { readInventory } from "../../../../src/features/catalog/inventory/readInventory";
import { CatalogItemSchema } from "../../../../src/gen/mymedia/v1/system_pb";
import {
  checks,
  inventoryCsv,
  inventoryRow,
  qualityBreakdown,
  stateLabel,
} from "../../../../src/features/catalog/inventory/report";

const first = create(CatalogItemSchema, {
  id: "a",
  state: "ready",
  title: "长夜",
  videoResolution: "1080p",
  measuredSeconds: 35.6,
  chineseSubtitles: "track",
  audioCodecs: ["aac", "flac"],
});
const second = create(CatalogItemSchema, {
  id: "b",
  chineseSubtitles: "missing",
  state: "offline",
});
const third = create(CatalogItemSchema, {
  id: "c",
  videoResolution: "4k",
  state: "review",
  refreshFailed: true,
});

test("reads every cursor once, updates overlapping files and counts distinct IDs", async () => {
  const load = vi.fn(async ({ after }: { after: string }) =>
    after
      ? { items: [{ ...first, title: "更新" }, third], next: "" }
      : { items: [first, second], next: "anchor" },
  );
  const progress = vi.fn();
  const { rows } = await readInventory(load, new AbortController().signal, progress, []);
  expect(load.mock.calls.map(([request]) => request.after)).toEqual(["", "anchor"]);
  expect(progress.mock.calls).toEqual([[2], [3]]);
  expect(rows.map((row) => row.id)).toEqual(["a", "b", "c"]);
  expect(rows[0]).toMatchObject({ title: "更新", audio: "AAC / FLAC", caption: "可切换中文" });
  expect(rows[0]).not.toHaveProperty("fields");
});

test("incomplete or cancelled inventories never return partial reports", async () => {
  const repeated = vi.fn(async () => ({ items: [first], next: "loop" }));
  const progress = vi.fn();
  const controller = new AbortController();
  await expect(readInventory(repeated, controller.signal, progress, [])).rejects.toThrow(
    "分页异常",
  );
  expect(repeated).toHaveBeenCalledTimes(2);
  await expect(
    readInventory(async () => ({ items: [], next: "empty" }), controller.signal, progress, []),
  ).rejects.toThrow("分页异常");
  const abort = vi.fn(async () => {
    controller.abort();
    return { items: [first], next: "again" };
  });
  await expect(readInventory(abort, controller.signal, progress, [])).rejects.toMatchObject({
    name: "AbortError",
  });
  await expect(readInventory(abort, controller.signal, progress, [])).rejects.toMatchObject({
    name: "AbortError",
  });
  expect(abort).toHaveBeenCalledOnce();
  expect(progress).toHaveBeenCalledOnce();
});

test("distinguishes unverified subtitles, missing subtitles and overlapping issues", () => {
  const rows = [first, second, third, { ...first, id: "d", chineseSubtitles: "hard" }].map(
    inventoryRow,
  );
  expect(checks.map(({ matches }) => rows.filter(matches).map((row) => row.id))).toEqual([
    ["a", "b", "c", "d"],
    ["b"],
    ["c"],
    ["c"],
    ["b"],
    ["c"],
  ]);
  expect(rows[3].caption).toBe("仅中文硬字幕");
  expect(qualityBreakdown(rows)).toEqual([
    { label: "1080P", count: 2 },
    { label: "4K", count: 1 },
    { label: "未知", count: 1 },
  ]);
  expect(stateLabel(rows[2])).toBe("未匹配 · 刷新失败");
});

test("escapes CSV quotes, newlines and formula prefixes and only adds paths on request", () => {
  const row = inventoryRow({ ...first, title: ' \t=SUM(1,2)\n"测试"', path: "@private/movie.mkv" });
  const csv = inventoryCsv([row], false);
  expect(csv).toMatch(/^\uFEFF"条目 ID","名称"/);
  expect(csv).toContain(`"' \t=SUM(1,2)\n""测试"""`);
  expect(csv).toContain('"35.6"\r\n');
  expect(csv).not.toContain("文件路径");
  expect(csv).not.toContain(row.path);
  expect(inventoryCsv([row], true)).toContain(`"'@private/movie.mkv"\r\n`);
  const unknown = inventoryRow({ ...first, measuredSeconds: NaN, state: "" });
  expect(stateLabel(unknown)).toBe("状态未知");
  expect(inventoryCsv([unknown], false)).toMatch(/,""\r\n$/);
});

test("never mixes literal fallback and indexed search within a report", async () => {
  const controller = new AbortController();
  await expect(
    readInventory(
      async ({ after }) =>
        after
          ? { items: [], next: "", literalSearch: true }
          : { items: [first], next: "next", literalSearch: false },
      controller.signal,
      vi.fn(),
      [],
    ),
  ).rejects.toThrow("搜索模式");
  const result = await readInventory(
    async () => ({ items: [first], next: "", literalSearch: true }),
    controller.signal,
    vi.fn(),
    [],
  );
  expect(result.literalSearch).toBe(true);
});

test("expands a gapped work by identity, including files with a translated title", async () => {
  const key = "a/tmdb-123";
  const work = create(CatalogItemSchema, { workKey: key, fields: [{ key: "files", value: "2" }] });
  const chinese = { key: "chinese", value: "track" };
  const scope = [{ key: "gaps", value: "yes" }, chinese];
  const { rows } = await readInventory(
    async (r) => {
      if (r.searchGroup === "series") {
        expect(r.criteria).toEqual(scope);
        return { items: [work], next: "", total: 1 };
      }
      expect(r.criteria).toEqual([chinese, { key: "workKey", value: key }]);
      return { items: [first, { ...first, id: "translation", title: "Translated" }], next: "" };
    },
    new AbortController().signal,
    vi.fn(),
    scope,
  );
  expect(rows.map((r) => r.title)).toEqual(["长夜", "Translated"]);
  await expect(
    readInventory(
      async (r) => (r.searchGroup ? { items: [work], next: "" } : { items: [first], next: "" }),
      new AbortController().signal,
      vi.fn(),
      scope,
    ),
  ).rejects.toThrow("作品文件");
  for (const page of [
    { items: [], next: "", total: 1 },
    { items: [first], next: "", total: 1 },
  ]) {
    await expect(
      readInventory(async () => page, new AbortController().signal, vi.fn(), scope),
    ).rejects.toThrow("缺集作品");
  }
});

test("inventory and quick exports both suppress private rows and path titles", async () => {
  const controller = new AbortController();
  const result = await readInventory(
    async ({ after }) =>
      after
        ? {
            items: [
              first,
              { ...second, path: "/.private-video/secret.mkv" },
              { ...third, title: "/video/episode.mkv" },
            ],
            next: "",
          }
        : { items: [first], provider: "av", next: "page" },
    controller.signal,
    vi.fn(),
    [],
  );
  const hidden = inventoryRow({ ...first, id: "extra", title: "/.private-video/hidden.mkv" });
  const report = inventoryCsv([...result.rows, hidden], true);
  expect(report).toContain("episode.mkv");
  expect(report).not.toMatch(/长夜|secret|hidden|private-video|\/video\//);
  expect(report.split("\r\n")).toHaveLength(3);
});
