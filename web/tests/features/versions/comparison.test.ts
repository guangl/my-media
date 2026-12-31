import { expect, it } from "vitest";
import {
  comparisonRows,
  technicalValues,
  versionPair,
} from "../../../src/features/versions/comparison";
import type { Report, Version } from "../../../src/features/versions/comparison";

const original: Version = {
  id: "a",
  path: "影片/原版.mkv",
  revision: "1",
  playable: true,
  eligible: true,
  manual: false,
  technical: "",
  bytes: 1572864,
  mbps: 5.216,
  info: {
    width: 3840,
    height: 2160,
    resolution: "4k",
    hdr: "yes",
    range: "Dolby Vision",
    duration: 3610,
    video: "hevc",
    audio: ["aac", "ac3"],
    container: "matroska,webm",
  },
};
const second = { ...original, id: "b", path: "影片/另一版.mkv" };
const third = { ...original, id: "c", path: "影片/备用.mkv", info: null, bytes: null, mbps: null };
const report: Report = { versions: [second, original, third], recommended: "c", preferred: "b" };

it("prefers precise dimensions and range, retaining the server's audio order", () => {
  expect(technicalValues(original)).toEqual({
    分辨率: "3840 × 2160",
    视频编码: "HEVC",
    动态范围: "Dolby Vision",
    音频编码: "AAC / AC3",
    平均码率: "5.22 Mbps",
    文件大小: "1.5 MiB",
    封装格式: "MKV",
    时长: "01:00:10",
  });
  expect(technicalValues({ ...original, info: { hdr: "yes", resolution: "720p" } })).toMatchObject({
    动态范围: "HDR",
    分辨率: "720P",
  });
  expect(technicalValues({ ...original, info: { hdr: "no" } }).动态范围).toBe("SDR");
});

it("does not count missing probe fields or rounding noise as differences", () => {
  const rows = comparisonRows(report, original, third);
  expect(rows.find((row) => row.label === "音频编码")).toMatchObject({
    right: "未知",
    different: false,
  });
  expect(rows.filter((row) => row.different).map((r) => r.label)).toEqual(["设备选择"]);
  const almost = { ...original, mbps: 5.217, bytes: original.bytes! + 1 };
  expect(comparisonRows(report, original, almost).some((r) => r.different)).toBe(false);
});

it("keeps device preference distinct from the recommendation and eligibility", () => {
  const rows = comparisonRows(report, { ...second, eligible: false }, third);
  expect(rows).toContainEqual({
    label: "设备选择",
    left: "设备首选",
    right: "推荐",
    different: true,
  });
  expect(rows).toContainEqual({
    label: "当前条件",
    left: "超出条件或参数不足",
    right: "符合",
    different: true,
  });
  const blocked = { ...original, playable: false, eligible: false };
  expect(comparisonRows(report, blocked, second)[0].left).toBe("暂不可播放");
});

it("compares against the recommended peer by default, retaining explicit picks as results change", () => {
  expect(versionPair(report, "a")).toEqual([original, third]);
  expect(versionPair(report, "c")).toEqual([third, second]);
  expect(versionPair(report, "a", ["a", "b"])).toEqual([original, second]);
  const changed = { ...report, versions: [third, original, second], recommended: "b" };
  expect(versionPair(changed, "a", ["c", "a"])).toEqual([third, original]);
  expect(versionPair(changed, "a", ["gone", "a"])).toEqual([original, second]);
  expect(versionPair({ ...report, versions: [original] }, "a")).toEqual([original, undefined]);
  expect(versionPair({ ...report, versions: [] }, "a")).toEqual([undefined, undefined]);
});
