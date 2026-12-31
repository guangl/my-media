import type { CatalogItem, Library } from "../../gen/mymedia/v1/system_pb";

export function isPrivatePath(path: string) {
  return /(?:^|[/\\])\.private-video(?:[/\\]|$)/i.test(path);
}

export function isPrivateItem(item: Pick<CatalogItem, "path" | "provider">) {
  return item.provider === "av" || isPrivatePath(item.path);
}

export function privateLibrary(lib: Pick<Library, "kind" | "roots">) {
  return lib.kind === "av" || lib.roots.some(isPrivatePath);
}
