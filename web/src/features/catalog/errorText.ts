import { ConnectError } from "@connectrpc/connect";

export function errorText(e: unknown) {
  return (e instanceof ConnectError && e.rawMessage) || "请求失败，检查服务连接后重试。";
}
