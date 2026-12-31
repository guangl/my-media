import { subscriptionRequest } from "../../api/client";
import type { Kind, Show, Snapshot, VideoKind } from "./model";

export const subscriptionOptions = {
  queryKey: ["subscriptions"],
  // Settings and the list share a snapshot that can contain private identifiers.
  // Release it as soon as the last observer leaves.
  gcTime: 0,
  queryFn: ({ signal }: { signal: AbortSignal }) =>
    subscriptionRequest<Snapshot>("state", { compact: true }, signal),
};

// The discovery calendar and the personal weekly view share the same public programme.
export function workSearchOptions(
  kind: Exclude<Kind, VideoKind>,
  q: string,
  period: number | string | null,
) {
  return {
    queryKey: ["subscription-search", kind, q, period],
    queryFn: async () => {
      const rows = await subscriptionRequest<Show[]>("discover", {
        kind,
        q,
        ...(typeof period === "number" ? { season: period } : {}),
      });
      return rows.filter((show) => !show.kind || show.kind === kind);
    },
    enabled: kind === "anime" || !!q,
    staleTime: 300000,
  };
}
