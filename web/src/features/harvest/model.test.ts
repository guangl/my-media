import { expect, it } from "vitest";
import { lines, selected } from "./model";
it("keeps source prefixes and mixed media in manual batches", () => {
  expect(lines("电影：tmdb:13\n剧集：Dark (2017)\n番号：ABC-123\n\nOrbit", "movie")).toEqual([
    { kind: "movie", query: "tmdb:13" },
    { kind: "series", query: "Dark (2017)" },
    { kind: "av", query: "ABC-123" },
    { kind: "movie", query: "Orbit" },
  ]);
});
it("groups editions by known identity and year and keeps revisions", () => {
  const entry = {
    id: "1",
    series: "Demo",
    year: "2017",
    provider: "tmdb",
    externalId: "7",
    revision: "5",
    path: "/media/one.mp4",
    season: "1",
  };
  const works = selected(
    [
      entry,
      { ...entry, id: "2", path: "/media/two.mp4" },
      { ...entry, id: "3", year: "2018" },
      { ...entry, id: "4", season: "2" },
    ],
    "series",
  );
  expect(works).toHaveLength(3);
  expect(works[0]).toMatchObject({
    provider: "tmdb",
    external: "7",
    year: 2017,
    source_files: ["one.mp4", "two.mp4"],
    targets: [
      { id: "1", revision: "5" },
      { id: "2", revision: "5" },
    ],
  });
  const privateEntry = { ...entry, provider: "av", title: "中文片名", externalId: "ABC-123" };
  expect(selected([privateEntry], "av")[0]).toMatchObject({ query: "ABC-123", external: "" });
});

it("uses the filename or title when no private media ID is available", () => {
  const row = {
    id: "1",
    series: "",
    year: "unknown",
    provider: "local",
    externalId: "",
    revision: "4",
    path: "/media/Demo.2024.mp4",
    season: "",
  };
  expect(selected([row], "av")[0]).toMatchObject({ query: "Demo.2024", year: undefined });
  expect(selected([{ ...row, path: "", title: "Fallback" }], "av")[0]?.query).toBe("Fallback");
  expect(selected([row], "movie")[0]?.query).toBe(row.path);
});
