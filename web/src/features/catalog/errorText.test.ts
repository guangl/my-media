import { ConnectError } from "@connectrpc/connect";
import { expect, test } from "vitest";
import { message } from "../common/message";
import { errorText } from "./errorText";

test("only display service-provided messages for connection errors", () => {
  for (const format of [message, errorText]) {
    expect(format(new ConnectError("文件版本已改变"))).toBe("文件版本已改变");
    expect(format(new Error("private path"))).not.toContain("private path");
    expect(format(null)).toContain("重试");
  }
});

test("keeps catalog error feedback visible when the service has no message", () => {
  expect(errorText(new ConnectError(""))).toContain("请求失败");
});
