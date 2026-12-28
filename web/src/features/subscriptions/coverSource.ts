import type { Item, Kind } from "./model";

const tmdb = /^https:\/\/image\.tmdb\.org\/t\/p\/w342\/[\w-]+\.(?:jpg|png|webp)$/;
const tvmaze =
  /^https:\/\/static\.tvmaze\.com\/uploads\/images\/medium_portrait\/\d+\/\d+\.(?:jpg|png|webp)$/;

const localPoster = /^\/images\/posters\/[a-f0-9]{64}-(?:1440-q90|(?:240|480|960)-q82)-v1\.webp$/;

export function subscriptionCover(item: Pick<Item, "image" | "preparation">) {
  const poster = item.preparation?.details?.poster;
  return !localPoster.test(item.image) && poster && localPoster.test(poster) ? poster : item.image;
}

export function isCoverSource(url?: string, kind: Kind = "anime"): url is string {
  if (!url) return false;
  if (localPoster.test(url)) return true;
  if (kind === "av") return false;
  if (kind === "movie" || kind === "series") {
    return tmdb.test(url) || (kind === "series" && tvmaze.test(url));
  }
  return url.startsWith("https://lain.bgm.tv/") || url.startsWith("https://r2.anibt.net/");
}
