import { useMemo, useState } from "react";
import { useQuery, useInfiniteQuery } from "@tanstack/react-query";
import { api } from "../../api/client";
import { readJson } from "../../api/management";
import type { CatalogItem, Library } from "../../gen/mymedia/v1/system_pb";
import { isEpisodic, localOnly } from "../libraries/options";
import { captionOptions, catalogFilters } from "./views/filters";
import type { CatalogFilterValues } from "./views/filters";
import { mergeCatalogPages } from "./catalogRowsState";

const emptyPage: CatalogItem[] = [];

export function useLibraryCatalog(
  lib: Library,
  work: CatalogItem | undefined,
  season: string,
  files: boolean,
  initialFilters: Partial<CatalogFilterValues> = {},
) {
  const episodic = isEpisodic(lib.kind);
  const view = episodic && !files ? "works" : "files";
  const grouped = view === "works" && !work;
  const initial = catalogFilters(work ? {} : initialFilters, grouped, localOnly(lib.kind));
  const [query, setQuery] = useState(initial.query);
  const [caption, setCaption] = useState(initial.caption);
  const [missingOnly, setMissingOnly] = useState(initial.missingOnly);
  const [order, setOrder] = useState(work ? "" : initial.sort);
  const sort = order || (work ? "episode_asc" : "pinyin_asc");
  const key = [lib.id, view, work?.workKey, season, grouped && missingOnly, query, sort, caption];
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
          criteria: [
            ...(grouped && missingOnly ? [{ key: "gaps", value: "yes" }] : []),
            ...(caption ? [{ key: "chinese", value: caption }] : []),
            ...(work ? [{ key: "workKey", value: work.workKey }] : []),
            ...(work && season ? [{ key: "season", value: season }] : []),
          ],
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
  const captionChoices = captionOptions.filter(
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
    libraryId: lib.id,
    items,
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
