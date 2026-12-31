import { afterEach, expect, test, vi } from "vitest";
import { create } from "@bufbuild/protobuf";
import { ContentUnitSchema } from "../../../src/gen/mymedia/v1/system_pb";
import {
  lastUnit,
  loadUnits,
  mediaSource,
  rememberUnit,
} from "../../../src/features/localMedia/player";

const item = { id: "file", revision: "7" };
afterEach(() => vi.unstubAllGlobals());

test("links to a versioned item without including the file or archive path", () => {
  expect(mediaSource("music", item)).toBe("/api/local-media/file/7/audio");
  expect(mediaSource("novel", item) + 2).toBe("/api/local-media/file/7/chapters/2");
  expect(mediaSource("comic", { id: "a/b", revision: "8" }) + 0).toBe(
    "/api/local-media/a%2Fb/8/pages/0",
  );
});

test("local positions belong to the current revision and a valid unit", () => {
  const data = new Map<string, string>();
  vi.stubGlobal("localStorage", {
    getItem: (key: string) => data.get(key) ?? null,
    setItem: data.set.bind(data),
  });
  expect(lastUnit(item, 2)).toBeUndefined();
  rememberUnit(item, 0);
  expect(lastUnit(item, 2)).toBe(0);
  rememberUnit(item, 1);
  expect(lastUnit(item, 2)).toBe(1);
  expect(lastUnit({ ...item, revision: "8" }, 2)).toBeUndefined();
  expect(lastUnit(item, 1)).toBeUndefined();
  rememberUnit(item, -1);
  expect(lastUnit(item, 2)).toBeUndefined();
  vi.stubGlobal("localStorage", { getItem: () => "bad" });
  expect(() => rememberUnit(item, 1)).not.toThrow();
  expect(lastUnit(item, 2)).toBeUndefined();
});

test("assembles complete directories in order while reusing the visible page", async () => {
  const all = Array.from({ length: 507 }, (_, i) =>
    create(ContentUnitSchema, { title: String(i) }),
  );
  const page = (offset: number) => ({
    contents: all.slice(offset, offset + 100),
    total: all.length,
  });
  const read = vi.fn(async (offset: number) => page(offset));
  expect(await loadUnits(page(200), 200, read)).toEqual(all);
  expect(read.mock.calls.flat()).toEqual([0, 100, 300, 400, 500]);
  await expect(loadUnits(page(0), 0, async () => ({ ...page(100), total: 508 }))).rejects.toThrow(
    "目录已变化",
  );
  await expect(loadUnits(page(0), 0, async () => page(500))).rejects.toThrow("目录已变化");
});
