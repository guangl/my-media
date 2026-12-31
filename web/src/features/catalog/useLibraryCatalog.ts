import { useMemo, useState } from "react";
import { useQuery, useInfiniteQuery } from "@tanstack/react-query";
import { api } from "../../api/client";
import { readJson } from "../../api/management";
import type { CatalogItem, Library } from "../../gen/mymedia/v1/system_pb";
import { activeCriteria } from "./criteria/model";
import type { Criteria } from "./criteria/model";
import { isEpisodic } from "../libraries/options";
import type { Filters } from "./savedFilters/model";
import { captions, catalogFilters, filterScope } from "./savedFilters/model";
import { mergeCatalogPages } from "./catalogRowsState";

const emptyPage: CatalogItem[] = [];

export function useLibraryCatalog(
  lib: Library,
  work: CatalogItem | undefined,
  season: string,
  files: boolean,
  initialFilters: Partial<Filters> = {},
) {
  const view = isEpisodic(lib.kind) && !files ? "works" : "files";
  const grouped = view === "works" && !work;
  const presetScope = filterScope(lib, grouped, !!work);
  const initial = catalogFilters(work ? {} : initialFilters, presetScope);
  const [query, setQuery] = useState(initial.query);
  const [filters, setFilters] = useState<Criteria>(initial.criteria ?? {});
  const active = activeCriteria(filters);
  const [caption, setCaption] = useState(initial.caption);
  const [missingOnly, setMissingOnly] = useState(initial.missingOnly);
  const [order, setOrder] = useState(initial.sort);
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
  function criteriaFor(gaps: boolean) {
    return [
      ...(grouped && gaps ? [{ key: "gaps", value: "yes" }] : []),
      ...(caption ? [{ key: "chinese", value: caption }] : []),
      ...(work ? [{ key: "workKey", value: work.workKey }] : []),
      ...(work && season ? [{ key: "season", value: season }] : []),
      ...active.map(({ key, value }) => ({ key, value })),
    ];
  }

  function fetchPage(
    after: string,
    signal: AbortSignal,
    { gaps = missingOnly, compact = false } = {},
  ) {
    return api.catalog(
      {
        libraryId: lib.id,
        after,
        skipStats: !!work || compact,
        displayOnly: compact,
        query,
        searchGroup: grouped ? "series" : "",
        sort: grouped ? "" : sort,
        criteria: criteriaFor(gaps),
      },
      { signal },
    );
  }

  const data = useInfiniteQuery({
    queryKey: ["catalog", ...key],
    initialPageParam: "",
    queryFn: ({ signal, pageParam }) => fetchPage(pageParam, signal),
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
    fetchPage,
    criteria: criteriaFor(missingOnly),
    filters,
    active,
    setFilters,
    filterScope: presetScope,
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
