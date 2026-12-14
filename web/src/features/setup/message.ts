import { ConnectError } from "@connectrpc/connect";

export function message(e: unknown) {
  return e instanceof ConnectError ? e.rawMessage : "无法连接服务，请重试";
}
