import { expect, it } from "vitest";
import { suggestion, describeTrack } from "./duplicateQuality";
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
