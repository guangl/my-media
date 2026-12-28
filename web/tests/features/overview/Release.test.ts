import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, test, vi } from "vitest";
import {
  compatibility,
  releaseOptions,
  ReleaseStatus,
} from "../../../src/features/overview/Release";
import type { Release } from "../../../src/features/overview/Release";

afterEach(() => vi.unstubAllGlobals());

function render(changes: Partial<Release>) {
  const release: Release = {
    state: "disabled",
    running: "0.1.0",
    built: "1700000000",
    api: 1,
    ...changes,
  };
  return renderToStaticMarkup(createElement(ReleaseStatus, { release }));
}

test("compares the generated Web API major independently from the release tag", () => {
  expect(compatibility(1)).toMatchObject({ webApi: 1, serverApi: 1, compatible: true });
  expect(compatibility().compatible).toBeNull();
  expect(render({ revision: "0123456789abcdef" })).toContain("提交 0123456789ab");
  expect(render({ api: undefined })).toContain("无法确认服务端 API 版本");
  const html = render({ api: 2, state: "current" });
  expect(html).toContain("当前已是最新版本");
  expect(html).toContain("Web API v1 与服务端 API v2 不兼容");
});

test("presents manual updates and escapes release notes", () => {
  const html = render({
    state: "available",
    tag: "v1.1.0",
    notes: "<img src=x>",
    checked: "2026-12-15T00:00:00Z",
  });
  expect(html).toContain("发现新版本 v1.1.0，请手动更新镜像");
  expect(html).toContain("检查于");
  expect(html).toContain("更新日志");
  expect(html).toContain("&lt;img src=x&gt;");
  expect(html).not.toContain("<button");
  expect(render({ state: "failed" })).toContain("更新检查失败");
  expect(render({})).toContain("未配置更新来源");
});

test("reads only the lightweight release endpoint and tolerates older servers", async () => {
  const fetcher = vi
    .fn()
    .mockResolvedValueOnce(
      Response.json({ running: "0.1.0", built: "1700000000", state: "failed", api: 1 }),
    )
    .mockResolvedValueOnce(new Response(null, { status: 404 }))
    .mockResolvedValueOnce(
      new Response("<html/>", { headers: { "content-type": "text/html; charset=UTF-8" } }),
    )
    .mockResolvedValueOnce(new Response(null, { status: 503 }));
  vi.stubGlobal("fetch", fetcher);
  const load = () => releaseOptions.queryFn({ signal: new AbortController().signal });
  expect(await load()).toMatchObject({ state: "failed", api: 1 });
  expect(await load()).toBeNull();
  expect(await load()).toBeNull();
  await expect(load()).rejects.toThrow();
  expect(fetcher.mock.calls.map(([path]) => path)).toEqual(Array(4).fill("/manage/release"));
});
