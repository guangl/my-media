import { infiniteQueryOptions } from "@tanstack/react-query";
import { api } from "../../../api/client";
import type { HistoryRange } from "./model";

export const historyKey = ["viewing", "history"];

export function historyQuery(range: HistoryRange | undefined) {
  return infiniteQueryOptions({
    networkMode: "always",
    queryKey: [...historyKey, range],
    enabled: !!range,
    gcTime: 0,
    initialPageParam: "",
    queryFn: ({ signal, pageParam }) =>
      api.watchState(
        { action: "history", after: pageParam, ...range },
        { signal, timeoutMs: 15000 },
      ),
    getNextPageParam: (last, _, __, seen) =>
      last.next && !seen.includes(last.next) ? last.next : undefined,
  });
}
