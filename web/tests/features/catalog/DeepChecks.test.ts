import { expect, it } from "vitest";
import { findingLocation } from "../../../src/features/catalog/DeepChecks";

it("shows the damaged byte instead of approximate decoder progress", () => {
  expect(findingLocation({ kind: "EBML 封装异常", byteOffset: 0, at: 12 })).toBe("字节偏移 0");
  expect(findingLocation({ kind: "音轨", at: 0, offsetMs: -280 })).toBe("音轨提前280 毫秒");
  expect(findingLocation({ kind: "黑屏", at: 12.345 })).toBe("12.3 秒");
});
