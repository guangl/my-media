import { expect, test } from "vitest";
import { pace } from "./BackgroundJobs";
test("queue estimate waits for a sample and rounds up", () => {
  expect(pace(0, 0)).toBe("");
  expect(pace(0, 4)).toContain("等待");
  expect(pace(2, 5)).toContain("3 分钟");
});
