import { afterEach, expect, test, vi } from "vitest";
import {
  localMediaOptions,
  readChapter,
  readProgress,
  writeProgress,
} from "../../src/api/localMedia";

const signal = new AbortController().signal;
afterEach(() => vi.unstubAllGlobals());

test("enables the interfaces only for explicit support", async () => {
  for (const enabled of [true, false, "true", 1, undefined]) {
    vi.stubGlobal("fetch", async () => Response.json({ enabled }));
    expect(await localMediaOptions.queryFn({ signal })).toBe(enabled === true);
  }
});

test("reads chapter text as plain text with a cancellable, uncached request", async () => {
  const send = vi.fn().mockResolvedValue(new Response("夜雨\n<正文>"));
  vi.stubGlobal("fetch", send);
  expect(await readChapter("/chapter", signal)).toEqual("夜雨\n<正文>");
  expect(send).toHaveBeenCalledWith("/chapter", { cache: "no-store", redirect: "error", signal });
});

test.each([
  [404, "不可用"],
  [409, "不可用"],
  [410, "不可用"],
  [413, "过大"],
  [422, "无法解析"],
  [503, "读取失败"],
  [200, "读取失败"],
] as const)("rejects a non-chapter response with status %i", async (status, error) => {
  vi.stubGlobal(
    "fetch",
    async () => new Response("error", { status, headers: { "Content-Type": "text/html" } }),
  );
  await expect(readChapter("/chapter", signal)).rejects.toThrow(error);
});

test("progress read and keepalive writes are revision scoped with conflict bodies", async () => {
  const item = { id: "file/item", revision: "2" };
  const value = { version: 2, index: 3, fraction: 0, positionMs: 3200 };
  const other = { ...value, version: 3, index: 1, positionMs: 1245 };
  const send = vi
    .fn()
    .mockResolvedValueOnce(Response.json(value))
    .mockResolvedValueOnce(Response.json(other, { status: 409 }))
    .mockResolvedValueOnce(Response.json(value))
    .mockResolvedValueOnce(new Response(null, { status: 404 }));
  vi.stubGlobal("fetch", send);
  expect(await readProgress(item)).toEqual(value);
  expect(await writeProgress(item, value)).toEqual({ current: other, conflict: true });
  expect(send).toHaveBeenCalledWith(
    "/api/local-media/file%2Fitem/2/progress",
    expect.objectContaining({
      method: "PUT",
      keepalive: true,
      redirect: "error",
      body: JSON.stringify(value),
    }),
  );
  await expect(writeProgress(item, value)).rejects.toThrow("版本");
  await expect(readProgress(item)).rejects.toThrow();
});
