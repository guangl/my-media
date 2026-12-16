import { expect, it } from "vitest";
import { suggestion, describeTrack, extraTrack, recommendation } from "./duplicateQuality";
import type { Candidate } from "./duplicateQuality";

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
it("prefers intact higher resolution versions only for comparable cuts", () => {
  expect(suggestion([low, high])).toBe("high");
  expect(suggestion([low, { ...high, problem: "容器损坏" }])).toBe("low");
  expect(suggestion([low, { ...high, path: "Film.Director's.Cut.mp4" }])).toBeUndefined();
  expect(suggestion([low, { ...high, info: { ...high.info, duration: 130 } }])).toBeUndefined();
  expect(suggestion([low, { ...low, id: "other" }])).toBeUndefined();
  expect(suggestion([low, { ...high, info: undefined }])).toBeUndefined();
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

it("explains a quality tie-break and flags unshared tracks including extra copies", () => {
  const track = { kind: "audio" as const, codec: "flac", language: "jpn", channels: 6 };
  const a = { ...high, info: { ...high.info, tracks: [track], video: "hevc" } };
  const b = { ...a, id: "other", info: { ...a.info, tracks: [track, track], hdr: "yes" } };
  expect(recommendation([a, b])).toEqual({ id: b.id, reason: "HDR" });
  expect(extraTrack(b, 0, [a, b])).toBe(false);
  expect(extraTrack(b, 1, [a, b])).toBe(true);
  expect(extraTrack(b, 0, [low])).toBe(false);
  expect(
    extraTrack(b, 0, [{ ...a, info: { ...a.info, tracks: [{ ...track, title: "评论" }] } }]),
  ).toBe(true);
  expect(suggestion([a, { ...a, id: "other", info: { ...a.info, chinese: "yes" } }])).toBe("other");
  expect(suggestion([a, { ...a, id: "other", bytes: "80000000" }])).toBe("other");
  expect(
    suggestion([a, { ...a, id: "other", bytes: "80000000", info: { ...a.info, video: "h264" } }]),
  ).toBeUndefined();
});
