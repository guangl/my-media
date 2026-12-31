import type { CatalogItem } from "../../gen/mymedia/v1/system_pb";

export function localArtwork(value: string) {
  const file =
    /^https:\/\/image\.tmdb\.org\/t\/p\/((?:w342|w500|w780|w1280|original)\/[\w-]+\.(?:jpg|png|webp))$/.exec(
      value,
    );
  if (file) return "/images/tmdb/" + file[1];
  return /^\/images\/(?:posters|catalog)\/[\w-]+\.webp$/.test(value) ? value : "";
}

// Numbered titles use their jacket only. A series poster is not a still.
export function catalogThumbnail(item: Pick<CatalogItem, "provider" | "episode" | "thumbnail">) {
  if (item.provider === "av") return "";
  if (item.episode && !item.thumbnail.startsWith("/images/catalog/")) return "";
  return item.thumbnail;
}
