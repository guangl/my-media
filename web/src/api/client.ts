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

export async function subscriptionRequest<T>(
  action: string,
  body: unknown = {},
  signal?: AbortSignal,
): Promise<T> {
  const response = await fetch("/api/subscriptions/" + encodeURIComponent(action), {
    method: "POST",
    cache: "no-store",
    redirect: "error",
    signal,
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(body),
  });
  if (!response.headers.get("content-type")?.includes("application/json")) {
    throw new Error("当前服务器未提供订阅接口");
  }
  const result = await response.json();
  if (!response.ok) throw new Error(result.detail || "订阅请求失败");
  return result;
}
