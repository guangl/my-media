import type { api } from "../../api/client";
import type { CatalogItem } from "../../gen/mymedia/v1/system_pb";

export type ChangeOptions = {
  scope?: string;
  provider?: string;
  externalId?: string;
  unlock?: string[];
  fields?: { key: string; value: string }[];
};

export function canRefresh(action: string) {
  return action === "refresh" || action === "recheck";
}

export function changeCatalogItems(
  client: Pick<typeof api, "changeItems">,
  libraryId: string,
  action: string,
  targets: CatalogItem[],
  extra: ChangeOptions,
) {
  const guarded =
    canRefresh(action) &&
    !extra.fields?.length &&
    !extra.unlock?.length &&
    !extra.provider &&
    !extra.externalId &&
    targets.every((row) => row.path && row.workKey);
  return client.changeItems({
    libraryId,
    action,
    ids: targets.map((row) => row.id),
    revisions: targets.map((row) => row.revision),
    ...extra,
    refreshIdentities: guarded
      ? targets.map(({ path, workKey, season, episode }) => ({ path, workKey, season, episode }))
      : [],
  });
}
