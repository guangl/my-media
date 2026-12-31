import { create } from "@bufbuild/protobuf";
import { expect, test } from "vitest";
import { CatalogItemSchema, LibrarySchema } from "../../../src/gen/mymedia/v1/system_pb";
import { remember, resultLabel, visibleResults } from "../../../src/features/search/model";

test("keep server ranking across pages while hiding private and retired libraries", () => {
  const movie = create(CatalogItemSchema, { id: "1", libraryId: "film", title: "星海" });
  const episode = create(CatalogItemSchema, { id: "2", libraryId: "tv", title: "星海" });
  const updated = { ...movie, title: "星海 2" };
  const hidden = [
    { id: "3", provider: "av" },
    { id: "4", path: "/vault/.private-video/test.mp4" },
    { id: "5", libraryId: "private", path: "relative.mp4" },
    { id: "6", libraryId: "removed" },
  ].map((changes) => ({ ...movie, ...changes }));
  expect(
    visibleResults(
      [{ items: [movie, ...hidden] }, { items: [episode, updated] }],
      [
        create(LibrarySchema, { id: "film" }),
        create(LibrarySchema, { id: "tv" }),
        create(LibrarySchema, { id: "private", roots: ["/media/.private-video"] }),
      ],
    ),
  ).toEqual([updated, episode]);
});

test("show season zero and the episode name without exposing the parent path", () => {
  const base = {
    path: "/root/clip.mkv",
    libraryName: "动画",
    episode: "7",
    videoResolution: "4k",
  };
  expect(resultLabel(create(CatalogItemSchema, base))).toEqual({
    title: "clip.mkv",
    description: "动画 · S01 E07 · 4K",
    detail: "clip.mkv",
  });
  const title = create(CatalogItemSchema, {
    ...base,
    series: "夏日",
    season: "0",
    fields: [
      { key: "date", value: "2024-04-02" },
      { key: "episodeTitle", value: "初见" },
    ],
  });
  expect(resultLabel(title)).toEqual({
    title: "夏日",
    description: "动画 · 2024 · S00 E07 · 4K",
    detail: "初见",
  });
});

test("keep at most six explicit searches, with separate entries for different categories", () => {
  const prior = Array.from({ length: 6 }, (_, index) => ({
    query: String(index),
    group: "work" as const,
  }));
  const next = remember(prior, { query: "2", group: "episode" });
  expect(next).toHaveLength(6);
  expect(remember(next, prior[2])).toEqual([
    prior[2],
    next[0],
    prior[0],
    prior[1],
    prior[3],
    prior[4],
  ]);
});
