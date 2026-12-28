import { expect, test } from "vitest";
import { pace, remaining } from "../../../src/features/tasks/queue";
test("queue estimate waits for a sample and rounds up", () => {
  expect(pace(1, 1190)).toBe("19 小时 50 分钟");
  expect(pace(2, 120)).toBe("1 小时");
  expect(pace(0, 0)).toBe("");
  expect(pace(0, 4)).toContain("等待");
  expect(pace(2, 5)).toContain("3 分钟");
});

test("remaining prefers measured progress and avoids stale estimates", () => {
  expect(remaining(6, 2, 5, 123)).toBe(9);
  expect(remaining(3, 0, 0, 10)).toBe(7);
  expect(remaining(12, 0, 0, 10)).toBeNull();
  expect(remaining(4, 4, 4)).toBeNull();
});
