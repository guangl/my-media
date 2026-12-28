import { expect, test } from "vitest";
import {
  describe,
  mediaRate,
  diskUsage,
  playbackClient,
} from "../../../src/features/common/status";
test("distinguishes unconfigured and unreachable databases", () => {
  expect(describe("connected")[0]).toBe("已连接");
  expect(describe("unconfigured")[0]).toBe("待配置");
  expect(describe("unavailable")[0]).toBe("连接失败");
  expect(describe("busy")).toEqual(["繁忙", expect.stringContaining("请稍后再试")]);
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

test("shows the Apple app name without losing version or unrelated client names", () => {
  expect(playbackClient("%E7%89%87%E5%B1%BF/61 CFNetwork/3896")).toBe("片屿/61 CFNetwork/3896");
  expect(playbackClient("MyMedia/60")).toBe("片屿/60");
  expect(playbackClient("MyMediaTools/3")).toBe("MyMediaTools/3");
  expect(playbackClient("")).toBe("客户端版本未上报");
});
