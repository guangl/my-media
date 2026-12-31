import { z } from "zod";
import type { CatalogItem, Favorite } from "../../../gen/mymedia/v1/system_pb";
import { info } from "../../libraries/fields";
import { localOnly } from "../../libraries/options";

const categories = {
  all: "全部",
  work: "作品",
  person: "人物",
  character: "角色",
};
export type Category = keyof typeof categories;
export const pageSize = 12;

export function creditSource(favorite: Favorite) {
  if (favorite.tmdbPersonId) return "TMDB #" + favorite.tmdbPersonId;
  if (favorite.bangumiCharacterId) return "Bangumi #" + favorite.bangumiCharacterId;
  return "";
}

export function favoriteKey(favorite: Favorite) {
  if (favorite.kind === "work") return "work:" + favorite.itemId;
  return favorite.kind + ":" + (creditSource(favorite) || "name:" + favorite.name.toLowerCase());
}

function searchText(value: string) {
  return value.normalize("NFKC").trim().toLowerCase();
}

export function favoritePage(
  favorites: readonly Favorite[],
  category: Category,
  query: string,
  offset: number,
) {
  const term = searchText(query);
  const matches = favorites.filter(
    (favorite) =>
      !term ||
      searchText([favorite.name, creditSource(favorite), favorite.itemId].join(" ")).includes(term),
  );
  const options = (Object.keys(categories) as Category[]).map((value) => {
    const count = value === "all" ? matches.length : matches.filter((f) => f.kind === value).length;
    return { value, label: categories[value] + " " + count };
  });
  const filtered = category === "all" ? matches : matches.filter((f) => f.kind === category);
  const last = Math.floor(Math.max(0, filtered.length - 1) / pageSize) * pageSize;
  const start = Math.min(offset, last);
  const rows = filtered.slice(start, start + pageSize);
  const ids = rows.filter((f) => f.kind === "work" && f.itemId).map((f) => f.itemId);
  return { rows, ids, options, start, total: filtered.length };
}

const credit = z.object({
  id: z.string().regex(/^[0-9]+$/),
  name: z.string(),
  role: z.string(),
  actors: z.array(z.unknown()).nullish(),
});

const credits = z.array(credit.nullable().catch(null));

function creditLinks(item: CatalogItem) {
  try {
    const parsed = credits.safeParse(JSON.parse(info(item, "_credits")));
    return parsed.data?.filter((entry) => entry !== null) ?? [];
  } catch {
    return [];
  }
}

// Catalog search returns substring matches. Like the Apple credit profile, verify the
// displayed credit and its provider ID before associating a work with a linked identity.
function matchesCredit(favorite: Favorite, item: CatalogItem) {
  if (localOnly(item.libraryKind)) return false;
  const character = favorite.kind === "character";
  const id = character ? favorite.bangumiCharacterId : favorite.tmdbPersonId;
  const fields = character ? ["characters"] : ["actors", "directors", "voices"];
  const links = id ? creditLinks(item) : [];
  return fields.some((field) => {
    const names = info(item, field)
      .split(/[、,，;；/\n]/)
      .map((name) => name.trim())
      .filter(Boolean);
    if (!id) return names.some((name) => name.toLowerCase() === favorite.name.toLowerCase());
    if (item.locked.includes(field)) return false;
    return links.some(
      (entry) =>
        entry.id === id &&
        names.includes(entry.name) &&
        (character
          ? item.provider === "bangumi" && !!entry.actors
          : item.provider === "tmdb" && !entry.actors && entry.role === field),
    );
  });
}

export function relatedWorks(favorite: Favorite, items: readonly CatalogItem[]) {
  const works = new Map<string, CatalogItem>();
  for (const item of items) {
    const key = item.workKey || item.id;
    if (!works.has(key) && matchesCredit(favorite, item)) works.set(key, item);
  }
  return [...works.values()];
}
