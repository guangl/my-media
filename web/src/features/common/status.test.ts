import { expect, test } from "vitest";
import { describe, mediaRate, diskUsage } from "./status";
test("distinguishes unconfigured and unreachable databases", () => {
  expect(describe("connected")[0]).toBe("已连接");
  expect(describe("unconfigured")[0]).toBe("待配置");
  expect(describe("unavailable")[0]).toBe("连接失败");
  expect(describe("other")[0]).toBe("未知");
});

test("labels the source estimate only when the player has no measurement", () => {
  expect(mediaRate(4123456, 8000000)).toBe("播放码率 4.12 Mbps");
  expect(mediaRate(null, 8000000)).toBe("片源平均码率 8.00 Mbps");
  expect(mediaRate(0, 0)).toBe("码率未知");
  expect(mediaRate()).toBe("码率未知");
});

test("data volume usage distinguishes an unavailable reading from an empty disk", () => {
  expect(diskUsage(null)).toBeNull();
  expect(diskUsage({ total: 0, free: 0 })).toBeNull();
  expect(diskUsage({ total: 1, free: 2 })).toBeNull();
  expect(diskUsage({ total: 2 ** 30, free: 2 ** 30 })?.percent).toBe(0);
  expect(diskUsage({ total: 2 ** 40, free: 2 ** 38 })).toEqual({
    used: "768.0 GiB",
    free: "256.0 GiB",
    total: "1.00 TiB",
    percent: 75,
  });
});
