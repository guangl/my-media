import type { CatalogItem, Library } from "../../gen/mymedia/v1/system_pb";
import { mergeCatalogPages } from "../catalog/catalogRowsState";
import { info } from "../libraries/fields";
import { isPrivateItem, privateLibrary } from "../libraries/privacy";

export const groups = [
  { value: "work", label: "作品" },
  { value: "episode", label: "分集" },
  { value: "person", label: "人物" },
  { value: "character", label: "角色" },
  { value: "", label: "全部文件" },
] as const;

export type SearchGroup = (typeof groups)[number]["value"];
export type Recent = { query: string; group: SearchGroup };

export function remember(previous: Recent[], next: Recent) {
  return [
    next,
    ...previous.filter((row) => row.query !== next.query || row.group !== next.group),
  ].slice(0, 6);
}

export function visibleResults(pages: { items: CatalogItem[] }[], libraries: Library[]) {
  // Cross-library results can include relative paths and unmatched files.
  const allowed = new Set(libraries.filter((lib) => !privateLibrary(lib)).map((lib) => lib.id));
  return mergeCatalogPages(pages, false).filter(
    (item) => allowed.has(item.libraryId) && !isPrivateItem(item),
  );
}

export function resultLabel(item: CatalogItem) {
  const episode =
    item.episode &&
    "S" + (item.season || "1").padStart(2, "0") + " E" + item.episode.padStart(2, "0");
  const year = info(item, "year") || info(item, "date").match(/^\d{4}/)?.[0];
  const file = item.path.split(/[/\\]/).pop();
  const title = item.title || item.series || file;
  return {
    title,
    description: [item.libraryName, year, episode, item.videoResolution.toUpperCase()]
      .filter(Boolean)
      .join(" · "),
    detail: info(item, "episodeTitle") || file,
  };
}
