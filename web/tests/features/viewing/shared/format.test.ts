import { create } from "@bufbuild/protobuf";
import { expect, test } from "vitest";
import { formatTime, videoTitle } from "../../../../src/features/viewing/shared/format";
import { CatalogItemSchema } from "../../../../src/gen/mymedia/v1/system_pb";

test("elapsed time never rolls over at a day and truncates fractional seconds", () => {
  expect([0, 61.999, 3600, 90061.5, -1, Infinity, NaN].map(formatTime)).toEqual([
    "00:00",
    "01:01",
    "1:00:00",
    "25:01:01",
    "00:00",
    "00:00",
    "00:00",
  ]);
});

test("video labels retain specials, long episode numbers and non-redundant titles", () => {
  const video = create(CatalogItemSchema, {
    title: "群岛",
    season: "0",
    episode: "105",
    fields: [{ key: "episodeTitle", value: "夏天" }],
  });
  expect(videoTitle(video)).toBe("群岛 · S00 E105 · 夏天");
  expect(videoTitle({ ...video, season: "", episode: "1", title: "夏天" })).toBe("夏天 · S01 E01");
  expect(videoTitle(create(CatalogItemSchema, { series: "春潮" }))).toBe("春潮");
  expect(videoTitle(create(CatalogItemSchema, { path: "/film/日出.mkv" }))).toBe("日出.mkv");
  expect(videoTitle(create(CatalogItemSchema))).toBe("未命名视频");
});
