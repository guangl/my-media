import type { Kind } from "./model";

const tmdb = /^https:\/\/image\.tmdb\.org\/t\/p\/w342\/[\w-]+\.(?:jpg|png|webp)$/;
const tvmaze =
  /^https:\/\/static\.tvmaze\.com\/uploads\/images\/medium_portrait\/\d+\/\d+\.(?:jpg|png|webp)$/;

export function isCoverSource(url?: string, kind: Kind = "anime"): url is string {
  if (!url || kind === "av") return false;
  if (kind === "movie" || kind === "series") {
    return tmdb.test(url) || (kind === "series" && tvmaze.test(url));
  }
  return url.startsWith("https://lain.bgm.tv/") || url.startsWith("https://r2.anibt.net/");
}
