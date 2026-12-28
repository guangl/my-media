import { postJson } from "../../../src/api/management";
import { expect, it, vi } from "vitest";
import { lines, previewLibrary } from "../../../src/features/harvest/model";
it("keeps source prefixes and mixed media in manual batches", () => {
  expect(lines("电影：tmdb:13\n剧集：Dark (2017)\n番号：ABC-123\n\nOrbit", "movie")).toEqual([
    { kind: "movie", query: "tmdb:13" },
    { kind: "series", query: "Dark (2017)" },
    { kind: "av", query: "ABC-123" },
    { kind: "movie", query: "Orbit" },
  ]);
});

vi.mock("../../../src/api/management", () => ({ postJson: vi.fn() }));

it("sends only ids and revisions for a selected preview and respects server grouping", async () => {
  const reply = { count: 1, works: [{ kind: "av", query: "ABC-123" }] };
  vi.mocked(postJson).mockResolvedValue(Response.json(reply));
  const entry = { id: "1", revision: "2", path: "/media/one.mp4", title: "本地片名" };
  expect(await previewLibrary("lib", "av", { targets: [entry] })).toEqual(reply);
  expect(postJson).toHaveBeenCalledWith("/manage/harvest", {
    action: "previewLibrary",
    library: "lib",
    kind: "av",
    targets: [{ id: "1", revision: "2" }],
  });
});
it("keeps a filtered library distinct from an explicit empty selection", async () => {
  vi.mocked(postJson).mockResolvedValue(Response.json({ count: 0, works: [] }));
  await previewLibrary("lib", "movie", { missing: "poster" });
  expect(postJson).toHaveBeenLastCalledWith("/manage/harvest", {
    action: "previewLibrary",
    library: "lib",
    kind: "movie",
    missing: "poster",
  });
});
