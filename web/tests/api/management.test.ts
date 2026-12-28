import { afterEach, expect, test, vi } from "vitest";
import { getResponse, postJson, readJson } from "../../src/api/management";

afterEach(() => {
  vi.unstubAllGlobals();
});

test("passes cancellation and cache options through without adding a request body", async () => {
  const send = vi.fn().mockResolvedValue(Response.json({ count: 3 }));
  vi.stubGlobal("fetch", send);
  const signal = AbortSignal.abort();
  const result = await readJson<{ count: number }>("/manage/summary", {
    signal,
    cache: "no-store",
  });
  expect(result.count).toBe(3);
  expect(send).toHaveBeenCalledWith("/manage/summary", { signal, cache: "no-store" });
});

test("rejects a failed JSON read and exposes raw redirects to artwork callers", async () => {
  const redirect = Response.redirect("https://example.invalid/cover");
  vi.stubGlobal(
    "fetch",
    vi
      .fn()
      .mockResolvedValueOnce(Response.json({}, { status: 503 }))
      .mockResolvedValueOnce(redirect),
  );
  await expect(readJson("/manage/runtime")).rejects.toThrow();
  expect(await getResponse("/manage/cover/a", { redirect: "manual" })).toBe(redirect);
});

test.each([null, {}, "work", { revision: 2 }])(
  "serializes %j exactly once and leaves conflicts readable",
  async (value) => {
    const send = vi.fn().mockResolvedValue(new Response("revision changed", { status: 409 }));
    vi.stubGlobal("fetch", send);
    const signal = new AbortController().signal;
    const response = await postJson("/manage/example", value, { signal });
    expect(send).toHaveBeenCalledWith("/manage/example", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(value),
      signal,
    });
    expect(response.status).toBe(409);
    expect(await response.text()).toBe("revision changed");
  },
);
