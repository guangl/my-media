import { create } from "@bufbuild/protobuf";
import { expect, test } from "vitest";
import {
  appendVideo,
  copyPlaylist,
  maxItems,
  moveVideo,
  pageOffset,
  playlistErrors,
  removeVideo,
} from "../../../../src/features/viewing/playlists/model";
import { PlaylistSchema } from "../../../../src/gen/mymedia/v1/system_pb";

const original = create(PlaylistSchema, {
  id: "list",
  title: "周末",
  summary: "假日精选",
  revision: 8,
  pinned: true,
  coverId: "c",
  currentId: "a",
  items: ["a", "missing", "c"],
});

test("keeps unloaded IDs, playback and cover across reordering and appending", () => {
  const moved = moveVideo(original, 2, 0);
  expect(moved.items).toEqual(["c", "a", "missing"]);
  expect(moveVideo(moved, 0, 2)).toEqual(original);
  expect(moveVideo(moved, 1, 1)).toBe(moved);
  expect(moveVideo(moved, -1, 0)).toBe(moved);
  expect(moveVideo(moved, 2, 3)).toBe(moved);
  expect(appendVideo(moved, "missing")).toBe(moved);
  expect(appendVideo(moved, "d")).toEqual({
    ...original,
    items: ["c", "a", "missing", "d"],
  });
  expect(original.items).toEqual(["a", "missing", "c"]);
});

test("only clears references when removing the referenced video", () => {
  expect(removeVideo(original, "missing")).toEqual({ ...original, items: ["a", "c"] });
  const noCover = removeVideo(original, "c");
  expect(noCover).toEqual({ ...original, items: ["a", "missing"], coverId: "" });
  const noCurrent = removeVideo(noCover, "a");
  expect(noCurrent.currentId).toBe("");
  expect(playlistErrors(removeVideo(noCurrent, "missing"))).toEqual({});
});

test("a conflict copy keeps the complete draft but starts a distinct revision history", () => {
  const draft = moveVideo(original, 1, 2);
  expect(copyPlaylist(draft, "new")).toEqual({
    ...original,
    items: ["a", "c", "missing"],
    id: "new",
    revision: 0,
    currentId: "",
  });
  expect(draft.revision).toBe(8);
  expect(draft.currentId).toBe("a");
});

test("checks the server's UTF-8 byte limits including multibyte characters", () => {
  const exact = { ...original, title: "片".repeat(100), summary: "🎬".repeat(1500) };
  expect(playlistErrors(exact)).toEqual({});
  for (const title of ["  \t", "空\0字符", exact.title + "a"]) {
    expect(playlistErrors({ ...original, title }).title).toBeTruthy();
  }
  for (const summary of ["\0", exact.summary + "a"]) {
    expect(playlistErrors({ ...original, summary }).summary).toBeTruthy();
  }
});

test("prevents a dangling cover and caps additions without trimming existing entries", () => {
  const full = {
    ...original,
    coverId: "",
    items: Array.from({ length: maxItems }, (_, i) => String(i)),
  };
  expect(appendVideo(full, "more")).toBe(full);
  expect(playlistErrors(full)).toEqual({});
  expect(playlistErrors({ ...full, coverId: "invalid" }).items).toBeTruthy();
  expect(playlistErrors({ ...full, items: [...full.items, "more"] }).items).toBeTruthy();
});

test("follows moved entries across pages and clamps after deleting the final row", () => {
  expect(pageOffset(10, 11, 10)).toBe(10);
  expect(pageOffset(9, 11, 10)).toBe(0);
  expect(pageOffset(10, 10, 10)).toBe(0);
  expect(pageOffset(10, 0, 10)).toBe(0);
});
