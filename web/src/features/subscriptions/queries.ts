import { subscriptionRequest } from "../../api/client";
import type { Snapshot } from "./model";

export const subscriptionOptions = {
  queryKey: ["subscriptions"],
  // Settings and the list share a snapshot that can contain private identifiers.
  // Release it as soon as the last observer leaves.
  gcTime: 0,
  queryFn: ({ signal }: { signal: AbortSignal }) =>
    subscriptionRequest<Snapshot>("state", { compact: true }, signal),
};
