import { afterEach, expect, test, vi } from "vitest";
import { localMediaOptions, readChapter } from "../../src/api/localMedia";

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
