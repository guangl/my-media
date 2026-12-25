import type { CatalogItem } from "../../gen/mymedia/v1/system_pb";

export function info(work: CatalogItem, key: string) {
  return work.fields.find((f) => f.key === key)?.value ?? "";
}
export function seasons(work: CatalogItem) {
  return info(work, "seasons")
    .split(",")
    .filter(Boolean)
    .sort((a, b) => Number(a) - Number(b));
}
