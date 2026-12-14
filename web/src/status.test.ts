import { expect, test } from "vitest";
import { describe } from "./status";
test("distinguishes unconfigured and unreachable databases", () => {
  expect(describe("connected")[0]).toBe("已连接");
  expect(describe("unconfigured")[0]).toBe("待配置");
  expect(describe("unavailable")[0]).toBe("连接失败");
  expect(describe("other")[0]).toBe("未知");
});
