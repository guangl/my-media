import { create } from "@bufbuild/protobuf";
import { expect, test, vi } from "vitest";
import type { CatalogItem } from "../../../../src/gen/mymedia/v1/system_pb";
import { CatalogItemSchema } from "../../../../src/gen/mymedia/v1/system_pb";
import { inventoryCsv } from "../../../../src/features/catalog/inventory/csv";

function file(id: string, title = "电影") {
  return create(CatalogItemSchema, {
    id,
    title,
    path: "/media/secret/" + id,
    provider: "tmdb",
    externalId: "456",
    season: "1",
    episode: "5",
    state: "ready",
    videoWidth: 1920,
    videoHeight: 1080,
    measuredSeconds: 3601.5,
    videoCodec: "hevc",
    audioCodecs: ["aac", "aac"],
    container: "matroska",
    dynamicRange: "hdr10",
    chineseSubtitles: "track",
    fields: [
      { key: "episodeTitle", value: "山与海" },
      { key: "episodeAirDate", value: "2026-12-31" },
      { key: "summary", value: "secret note" },
    ],
  });
}

function work(key: string, missing = "") {
  return create(CatalogItemSchema, {
    title: "同名",
    workKey: key,
    fields: [
      { key: "year", value: key },
      { key: "episodes", value: "4" },
      { key: "files", value: "5" },
      { key: "seasons", value: "12,2,0" },
      { key: "missing", value: missing },
      { key: "issues", value: "1" },
      { key: "pending", value: "0" },
    ],
  });
}

function page(items: CatalogItem[], next = "") {
  return { items, next, provider: "" };
}

function options() {
  return {
    grouped: false,
    missingOnly: false,
    signal: new AbortController().signal,
    progress: vi.fn(),
    fetchPage: vi.fn<Parameters<typeof inventoryCsv>[0]["fetchPage"]>(),
  };
}

test("walks the filtered results independently, keeping the latest overlap in place", async () => {
  const request = options();
  request.fetchPage
    .mockResolvedValueOnce(page([file("one", "旧片名"), file("two", "第二项")], "next"))
    .mockResolvedValueOnce(page([file("one", '电影,"冬"\n重映')]));
  const { blob, count, skipped } = await inventoryCsv(request);
  expect(count).toBe(2);
  expect(skipped).toBe(0);
  expect(request.fetchPage.mock.calls).toEqual([
    ["", request.signal, false],
    ["next", request.signal, false],
  ]);
  expect(request.progress.mock.calls).toEqual([
    [1, false],
    [2, false],
  ]);
  expect(blob.type).toBe("text/csv;charset=utf-8");
  expect(new Uint8Array(await blob.slice(0, 3).arrayBuffer())).toEqual(
    new Uint8Array([239, 187, 191]),
  );
  const text = await blob.text();
  expect(text).not.toMatch(/旧片名|secret/);
  const lines = text.split("\r\n");
  expect(lines).toHaveLength(4);
  expect(lines[1]).toBe(
    '"电影,""冬"" 重映","1","5","山与海","2026-12-31","已匹配","tmdb","456","1920 × 1080","HDR10","3601.5","matroska","HEVC / AAC","可切换中文"',
  );
  expect(lines[2]).toContain("第二项");
});

test("exports selected snapshots without fetching, escaping spreadsheet formula prefixes in all fields", async () => {
  const request = options();
  const selection = ["\t =1", "\r\n+2", "\u200b-3", "@name", "＝4", "＋5", "－6", "＠test"].map(
    (title, i) => file(String(i), title),
  );
  selection[0].externalId = '=HYPERLINK("bad")';
  const { blob } = await inventoryCsv({ ...request, selection });
  expect(request.fetchPage).not.toHaveBeenCalled();
  const text = await blob.text();
  for (const line of text.split("\r\n").slice(1, -1)) expect(line.startsWith("\"'")).toBe(true);
  expect(text).toContain('"\'=HYPERLINK(""bad"")"');
});

test("joins paged gap details by work key and never adds extra works to the result", async () => {
  const request = options();
  request.fetchPage
    .mockResolvedValueOnce(page([work("2021", "第 3 集")], "gaps"))
    .mockResolvedValueOnce(page([work("2019", "第 8 集"), work("2020", "第 7 集")]))
    .mockResolvedValueOnce(page([work("2020")], "works"))
    .mockResolvedValueOnce(page([work("2021"), work("2022")]));
  const { blob, count } = await inventoryCsv({ ...request, grouped: true });
  expect(count).toBe(3);
  expect(request.progress.mock.calls).toEqual([
    [1, true],
    [2, true],
    [1, false],
    [2, false],
  ]);
  expect((await blob.text()).split("\r\n").slice(1, -1)).toEqual([
    '"同名","2020","0、2、12","4","第 7 集","5","1","0"',
    '"同名","2021","0、2、12","4","第 3 集","5","1","0"',
    '"同名","2022","0、2、12","4","","5","1","0"',
  ]);
});

test("reuses the missing-only response when already filtering by gaps", async () => {
  const request = options();
  request.fetchPage.mockResolvedValueOnce(page([work("2020", "第 2 集")]));
  const { blob } = await inventoryCsv({ ...request, grouped: true, missingOnly: true });
  expect(await blob.text()).toContain("第 2 集");
  expect(request.fetchPage.mock.calls).toEqual([["", request.signal, true]]);
});

test("omits private records on every page and in selections", async () => {
  const request = options();
  const privateItems = [
    { ...file("a", "secret"), provider: "av" },
    { ...file("b", "secret"), path: "X:\\.Private-video\\sample.mp4" },
  ];
  request.fetchPage
    .mockResolvedValueOnce(page([file("a"), file("c")], "2"))
    .mockResolvedValueOnce(page(privateItems, "3"))
    .mockResolvedValueOnce({ ...page([file("d", "secret")]), provider: "av" });
  const result = await inventoryCsv(request);
  expect(result.count).toBe(1);
  expect(result.skipped).toBe(3);
  expect(await result.blob.text()).not.toContain("secret");
  const selected = await inventoryCsv({ ...request, selection: privateItems });
  expect(selected.count).toBe(0);
  expect(selected.skipped).toBe(2);
});

test("redacts path fallback titles and keeps a private overlap suppressed", async () => {
  const request = options();
  request.fetchPage
    .mockResolvedValueOnce(
      page([{ ...work("2020"), title: "/secret/.private-video/hidden.mp4" }], "2"),
    )
    .mockResolvedValueOnce(
      page([
        { ...work("2020"), title: "hidden" },
        { ...work("2021"), title: "/secret/path/report.mkv" },
      ]),
    );
  const { blob, skipped, count } = await inventoryCsv({
    ...request,
    grouped: true,
    missingOnly: true,
  });
  expect(skipped).toBe(1);
  expect(count).toBe(1);
  expect(await blob.text()).toContain("report.mkv");
  expect(await blob.text()).not.toMatch(/hidden|secret/);
});

test("fails without a partial export on a lost page, malformed identity, or cursor cycle", async () => {
  const request = options();
  request.fetchPage
    .mockResolvedValueOnce(page([file("1")], "a"))
    .mockResolvedValueOnce(page([file("2")], "b"))
    .mockResolvedValueOnce(page([file("3")], "a"));
  await expect(inventoryCsv(request)).rejects.toThrow("Repeated catalog cursor");
  expect(request.fetchPage).toHaveBeenCalledTimes(3);
  request.fetchPage.mockResolvedValueOnce(page([file("1")], "a")).mockResolvedValueOnce(page([]));
  await expect(inventoryCsv(request)).rejects.toThrow("Empty catalog page");
  request.fetchPage.mockResolvedValueOnce(page([file("")]));
  await expect(inventoryCsv(request)).rejects.toThrow("Missing catalog identity");
  request.fetchPage.mockResolvedValueOnce(page([work("")]));
  await expect(inventoryCsv({ ...request, grouped: true })).rejects.toThrow("Missing gap identity");
  request.fetchPage
    .mockResolvedValueOnce(page([file("1")], "a"))
    .mockRejectedValueOnce(new Error("offline"));
  await expect(inventoryCsv(request)).rejects.toThrow("offline");
});

test("cancelling an in-flight export ignores late responses, even if the transport resolves", async () => {
  const request = options();
  const controller = new AbortController();
  request.fetchPage.mockImplementation(async () => {
    controller.abort();
    return page([file("1")], "a");
  });
  await expect(inventoryCsv({ ...request, signal: controller.signal })).rejects.toMatchObject({
    name: "AbortError",
  });
  await expect(inventoryCsv({ ...request, signal: controller.signal })).rejects.toMatchObject({
    name: "AbortError",
  });
  expect(request.fetchPage).toHaveBeenCalledTimes(1);
});
