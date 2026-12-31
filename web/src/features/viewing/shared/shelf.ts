import { queryOptions, useQuery } from "@tanstack/react-query";
import { api } from "../../../api/client";
import type { CatalogItem } from "../../../gen/mymedia/v1/system_pb";

export const shelfOptions = queryOptions({
  networkMode: "always",
  queryKey: ["viewing", "shelf", "list"],
  queryFn: ({ signal }) => api.shelf({ action: "list" }, { signal, timeoutMs: 15000 }),
});

// The list responses contain IDs only. Fetch the visible entries, independently
// of their presentation order, and preserve missing members in the caller.
export function useVideos(ids: readonly string[]) {
  const unique = [...new Set(ids.filter(Boolean))].sort();
  return useQuery({
    networkMode: "always",
    queryKey: ["viewing", "videos", "items", unique],
    enabled: unique.length > 0,
    queryFn: async ({ signal }) => {
      const results = new Map<string, CatalogItem>();
      for (let i = 0; i < unique.length; i += 50) {
        const page = await api.catalog(
          { itemIds: unique.slice(i, i + 50), skipStats: true, includeProgress: true },
          { signal, timeoutMs: 15000 },
        );
        for (const item of page.items) results.set(item.id, item);
      }
      return results;
    },
  });
}
