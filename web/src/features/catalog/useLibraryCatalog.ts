import { useMemo, useState } from "react";
import { useQuery, useInfiniteQuery } from "@tanstack/react-query";
import { api } from "../../api/client";
import { readJson } from "../../api/management";
import type { CatalogItem, Library } from "../../gen/mymedia/v1/system_pb";
import { activeCriteria } from "./criteria/model";
import type { Criteria } from "./criteria/model";
import { captions, filterScope } from "./savedFilters/model";
import { mergeCatalogPages } from "./catalogRowsState";

const emptyPage: CatalogItem[] = [];

export function useLibraryCatalog(
  lib: Library,
  work: CatalogItem | undefined,
  season: string,
  files: boolean,
) {
  const [query, setQuery] = useState("");
  const [filters, setFilters] = useState<Criteria>({});
  const active = activeCriteria(filters);
  const [caption, setCaption] = useState("");
  const [missingOnly, setMissingOnly] = useState(false);
  const episodic = ["anime", "series", "documentary"].includes(lib.kind);
  const view = episodic && !files ? "works" : "files";
  const grouped = view === "works" && !work;
  const [order, setOrder] = useState("");
  const sort = order || (work ? "episode_asc" : "pinyin_asc");
  const key = [
    lib.id,
    view,
    work?.workKey,
    season,
    grouped && missingOnly,
    query,
    sort,
    caption,
    filters,
  ];
  const criteria = [
    ...(grouped && missingOnly ? [{ key: "gaps", value: "yes" }] : []),
    ...(caption ? [{ key: "chinese", value: caption }] : []),
    ...(work ? [{ key: "workKey", value: work.workKey }] : []),
    ...(work && season ? [{ key: "season", value: season }] : []),
    ...active.map(({ key, value }) => ({ key, value })),
  ];
  const data = useInfiniteQuery({
    queryKey: ["catalog", ...key],
    initialPageParam: "",
    queryFn: ({ signal, pageParam }) =>
      api.catalog(
        {
          libraryId: lib.id,
          after: pageParam,
          skipStats: !!work,
          query,
          searchGroup: grouped ? "series" : "",
          sort: grouped ? "" : sort,
          criteria,
        },
        { signal },
      ),
    getNextPageParam: (last, _, __, params) =>
      last.next && !params.includes(last.next) ? last.next : undefined,
    gcTime: 30000,
    refetchInterval: (q) =>
      q.state.data?.pages.length === 1 ? (grouped && missingOnly ? 60000 : 5000) : false,
  });
  const scope = new URLSearchParams({
    query,
    work: work?.workKey ?? "",
    season: work ? season : "",
  });
  const options = useQuery<{ state: string; caption: string }[]>({
    queryKey: ["catalogFilters", lib.id, scope.toString()],
    refetchInterval: 15000,
    queryFn: async ({ signal }) => {
      return readJson<{ state: string; caption: string }[]>(
        "/manage/catalog-filters/" + lib.id + "?" + scope,
        { signal },
      );
    },
  });
  const available = options.data;
  const captionChoices = captions.filter(
    ({ value }) =>
      value === caption ||
      options.isError ||
      available?.some((pair) => pair.caption === (value === "no" ? "missing" : value)),
  );
  const first = data.data?.pages[0];
  const items = useMemo(
    () => (data.data ? mergeCatalogPages(data.data.pages, grouped) : emptyPage),
    [data.data, grouped],
  );
  return {
    items,
    criteria,
    filters,
    active,
    setFilters,
    filterScope: filterScope(lib, grouped, !!work),
    view,
    grouped,
    first,
    data,
    options,
    captionChoices,
    caption,
    setCaption,
    missingOnly,
    setMissingOnly,
    setQuery,
    query,
    key,
    sort,
    setOrder,
  };
}
