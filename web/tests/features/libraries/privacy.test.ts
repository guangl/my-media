import { expect, test } from "vitest";
import {
  isPrivateItem,
  isPrivatePath,
  privateLibrary,
} from "../../../src/features/libraries/privacy";

test("private paths use whole directory names, even for unmatched files", () => {
  for (const path of [
    ".private-video",
    ".private-video/1",
    "/vault/.PRIVATE-VIDEO/",
    "D:\\.private-video\\1",
  ]) {
    expect(isPrivatePath(path)).toBe(true);
    expect(isPrivateItem({ path, provider: "local" })).toBe(true);
  }
  expect(isPrivateItem({ path: "movie.mp4", provider: "av" })).toBe(true);
  expect(isPrivateItem({ path: "/films/.private-video-2/file", provider: "tmdb" })).toBe(false);
});

test("protects a private library even when the work cards have no paths", () => {
  expect(privateLibrary({ kind: "movie", roots: ["/media", "/vault/.private-video"] })).toBe(true);
  expect(privateLibrary({ kind: "av", roots: [] })).toBe(true);
  expect(privateLibrary({ kind: "series", roots: ["/archive"] })).toBe(false);
});
