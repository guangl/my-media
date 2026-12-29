import { create } from "@bufbuild/protobuf";
import { ConnectError } from "@connectrpc/connect";
import { expect, test, vi } from "vitest";
import { CatalogItemSchema } from "../../../src/gen/mymedia/v1/system_pb";
import { changeCatalogItems } from "../../../src/features/catalog/catalogChanges";
import { mediaFacts } from "../../../src/features/catalog/mediaFacts";

const identity = { path: "one.mkv", workKey: "series", season: "1", episode: "2" };
const original = create(CatalogItemSchema, {
  id: "episode",
  libraryId: "library",
  revision: "1",
  ...identity,
});

test("refresh sends the snapshot once, including the selected scope", async () => {
  const client = { changeItems: vi.fn().mockResolvedValue({ affected: 1 }) };
  await changeCatalogItems(client, "library", "refresh", [original], { scope: "season" });
  expect(client.changeItems).toHaveBeenCalledExactlyOnceWith({
    libraryId: "library",
    action: "refresh",
    scope: "season",
    ids: ["episode"],
    revisions: ["1"],
    refreshIdentities: [identity],
  });
});

test("edits, unlocks and incomplete snapshots require exact revisions", async () => {
  for (const [action, row, extra] of [
    ["edit", original, {}],
    ["refresh", original, { unlock: ["title"] }],
    ["recheck", create(CatalogItemSchema, { ...original, workKey: "" }), {}],
  ] as const) {
    const client = { changeItems: vi.fn().mockResolvedValue({}) };
    await changeCatalogItems(client, "library", action, [row], {
      ...extra,
      unlock: extra && "unlock" in extra ? [...extra.unlock] : [],
    });
    expect(client.changeItems.mock.calls[0][0].refreshIdentities).toEqual([]);
  }
});

test("neither a rejection nor an ambiguous network failure is replayed", async () => {
  for (const failure of [new ConnectError("整批未提交"), new Error("offline")]) {
    const client = { changeItems: vi.fn().mockRejectedValue(failure) };
    await expect(changeCatalogItems(client, "library", "recheck", [original], {})).rejects.toBe(
      failure,
    );
    expect(client.changeItems).toHaveBeenCalledExactlyOnceWith(
      expect.objectContaining({ refreshIdentities: [identity] }),
    );
  }
});

test("file facts use measured values independently of the legacy summary", () => {
  const item = create(CatalogItemSchema, {
    path: "one.mkv",
    technical: "旧摘要",
    container: "matroska,webm",
    videoCodec: "hevc",
    audioCodecs: ["aac", "aac"],
    videoWidth: 1920,
    videoHeight: 1080,
    measuredSeconds: 3723.8,
    dynamicRange: "HDR10",
  });
  expect(mediaFacts(item)).toEqual([
    ["封装格式", "MKV"],
    ["视频 / 音频编码", "HEVC / AAC"],
    ["时长", "01:02:03"],
    ["分辨率", "1920 × 1080"],
    ["动态范围", "HDR10"],
    ["媒体参数", "旧摘要"],
  ]);
  expect(mediaFacts(original)).toEqual([]);
});

test("file summaries format probe aliases, codecs and legacy decimal seconds", () => {
  const item = create(CatalogItemSchema, {
    path: "电影/超辉夜姬！.mkv",
    technical: "matroska,webm · hevc / eac3 · 8523.2 秒 · 4k",
    videoResolution: "4k",
  });
  expect(mediaFacts(item)).toEqual([
    ["分辨率", "4K"],
    ["媒体参数", "MKV · HEVC / EAC3 · 02:22:03 · 4K"],
  ]);
  item.measuredSeconds = 65.9;
  expect(mediaFacts(item)).toContainEqual(["媒体参数", "MKV · HEVC / EAC3 · 00:01:05 · 4K"]);
});
