export function localArtwork(value: string) {
  const file =
    /^https:\/\/image\.tmdb\.org\/t\/p\/((?:w342|w500|w780|w1280|original)\/[\w-]+\.(?:jpg|png|webp))$/.exec(
      value,
    );
  if (file) return "/images/tmdb/" + file[1];
  return /^\/images\/(?:posters|catalog)\/[\w-]+\.webp$/.test(value) ? value : "";
}
