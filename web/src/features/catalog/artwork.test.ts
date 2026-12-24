import { expect, test } from "vitest";
import { catalogWorkKey } from "./Works";
import { localArtwork } from "./artwork";

test("routes artwork through local storage and rejects unknown origins and paths", () => {
  expect(localArtwork("https://image.tmdb.org/t/p/w1280/ocean.jpg")).toBe(
    "/images/tmdb/w1280/ocean.jpg",
  );
  expect(localArtwork("/images/posters/season-1.webp")).toBe("/images/posters/season-1.webp");
  for (const url of [
    "https://example.org/t/p/w500/x.jpg",
    "/images/catalog/../key.webp",
    "https://image.tmdb.org/t/p/w999/x.jpg",
  ])
    expect(localArtwork(url)).toBe("");
});

test("keeps work previews from different libraries separate", () => {
  expect(catalogWorkKey("anime", "same")).not.toEqual(catalogWorkKey("series", "same"));
  expect(catalogWorkKey("anime", "same")).not.toEqual(catalogWorkKey("anime", "other"));
});
