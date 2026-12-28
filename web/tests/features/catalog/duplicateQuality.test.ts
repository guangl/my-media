import { expect, it } from "vitest";
import {
  describeTrack,
  extraTrack,
  keepLabel,
} from "../../../src/features/catalog/duplicateQuality";
import type { Candidate } from "../../../src/features/catalog/duplicateQuality";

const low: Candidate = {
  id: "low",
  revision: "1",
  series: "Film",
  year: "",
  path: "Film.720p.mp4",
  inode: "1:1",
  links: 1,
  bytes: "100",
  problem: "",
  info: { duration: 120, width: 1280, height: 720 },
};
const high = {
  ...low,
  id: "high",
  path: "Film.1080p.mp4",
  info: { duration: 120, width: 1920, height: 1080 },
};
it("localizes recommendations and handles unknown server criteria", () => {
  expect(keepLabel("hdr")).toBe("建议保留 · HDR");
  expect(keepLabel("average_bitrate")).toBe("建议保留 · 同编码平均码率");
  expect(keepLabel("future")).toBe("建议保留");
});
it("distinguishes track languages and audio formats", () => {
  expect(
    describeTrack({
      kind: "audio",
      language: "jpn",
      channels: 6,
      codec: "aac",
      rate: "48000",
      bitrate: "384000",
    }),
  ).toBe("音轨 · jpn · aac · 6 声道 · 48000 Hz · 384 kbps");
  expect(describeTrack({ kind: "subtitle", codec: "ass" })).toBe("字幕 · 语言未知 · ass");
});

it("flags unshared tracks including extra copies", () => {
  const track = { kind: "audio" as const, codec: "flac", language: "jpn", channels: 6 };
  const a = { ...high, info: { ...high.info, tracks: [track], video: "hevc" } };
  const b = { ...a, id: "other", info: { ...a.info, tracks: [track, track], hdr: "yes" } };
  expect(extraTrack(b, 0, [a, b])).toBe(false);
  expect(extraTrack(b, 1, [a, b])).toBe(true);
  expect(extraTrack(b, 0, [low])).toBe(false);
  expect(
    extraTrack(b, 0, [{ ...a, info: { ...a.info, tracks: [{ ...track, title: "评论" }] } }]),
  ).toBe(true);
});

it("distinguishes a missing probe from an inspected file without matching tracks", () => {
  const file: Candidate = { ...low, info: { tracks: [{ kind: "subtitle" }] } };
  expect(extraTrack(file, 0, [high])).toBe(false);
  expect(extraTrack(file, 0, [{ ...high, info: { tracks: [] } }])).toBe(true);
  expect(
    extraTrack(file, 0, [{ ...high, info: { tracks: [{ kind: "subtitle", language: "und" }] } }]),
  ).toBe(false);
});
