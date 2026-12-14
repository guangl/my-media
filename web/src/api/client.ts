import { createClient } from "@connectrpc/connect";
import { createConnectTransport } from "@connectrpc/connect-web";
import { SystemService } from "../gen/mymedia/v1/system_pb";
export const api = createClient(
  SystemService,
  createConnectTransport({ baseUrl: location.origin, useBinaryFormat: true }),
);
export const statusOptions = {
  queryKey: ["system", location.origin],
  queryFn: ({ signal }: { signal: AbortSignal }) => api.getStatus({}, { signal, timeoutMs: 5000 }),
};
