import type { CatalogItem, ContentUnit, Library } from "../../gen/mymedia/v1/system_pb";

type Navigation = {
  item: CatalogItem;
  index: number;
  onIndexChange: (index: number) => void;
  source: string;
};
export type ComicReaderProps = Navigation & { total: number };
export type LocalPlayerProps = Navigation & {
  lib: Library;
  units: ContentUnit[];
  resume: boolean;
  autoPlay?: boolean;
  onFinish?: () => void;
  onPreviousFile?: () => void;
};

export function mediaSource(kind: string, item: Pick<CatalogItem, "id" | "revision">) {
  const base =
    "/api/local-media/" +
    encodeURIComponent(item.id) +
    "/" +
    encodeURIComponent(item.revision) +
    "/";
  if (kind === "music") return base + "audio";
  if (kind === "comic") return base + "pages/";
  return base + "chapters/";
}

type Identity = Pick<CatalogItem, "id" | "revision">;
const positionKey = (item: Identity) => "mymedia:unit:" + item.id;

export function lastUnit(item: Identity, total: number) {
  try {
    const raw = localStorage.getItem(positionKey(item));
    if (raw !== null) {
      const { revision, index } = JSON.parse(raw);
      if (revision === item.revision && Number.isInteger(index) && index >= 0 && index < total) {
        return index as number;
      }
    }
  } catch {
    // Storage may be unavailable or contain an old record.
  }
  return undefined;
}

export function rememberUnit(item: Identity, index: number) {
  try {
    localStorage.setItem(positionKey(item), JSON.stringify({ revision: item.revision, index }));
  } catch {
    // The controls also work in browsers without persistent storage.
  }
}

type Page = { contents: ContentUnit[]; total: number };
export const pageSize = 100;

// Only audio and text navigation need all marker names. Images are addressed directly by page.
export async function loadUnits(
  current: Page,
  offset: number,
  read: (start: number) => Promise<Page>,
) {
  const { total } = current;
  const units: ContentUnit[] = [];
  for (let start = 0; start < total; start += 4 * pageSize) {
    const batch = [];
    for (let i = start; i < Math.min(start + 4 * pageSize, total); i += pageSize) {
      batch.push(i === offset ? current : read(i));
    }
    for (const page of await Promise.all(batch)) {
      if (
        page.total !== total ||
        page.contents.length !== Math.min(total - units.length, pageSize)
      ) {
        throw new Error("目录已变化，请重新打开。");
      }
      units.push(...page.contents);
    }
  }
  return units;
}
