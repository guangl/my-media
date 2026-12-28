import { expect, it } from "vitest";
import { indexSubscriptions, subscriptionKey } from "../../../src/features/subscriptions/model";
import type { Show } from "../../../src/features/subscriptions/model";
import {
  videoDetails,
  videoMatches,
  videoQuery,
} from "../../../src/features/subscriptions/videoDiscovery";

const series: Show = {
  kind: "series",
  title: "夜航",
  year: 2026,
  season: 2,
  total: 6,
  ref: "test:1",
  source: "测试片库",
  bgm: 0,
  day: 0,
  enabled: false,
};
const movie: Show = { ...series, kind: "movie", season: 0 };
const privateVideo: Show = {
  ...movie,
  kind: "av",
  title: "ABC-123",
  ref: "av:ABC-123",
  year: 0,
  source: undefined,
};

it("仅电视剧提交季号，空查找和无效季号不能发起请求", () => {
  expect(videoQuery("av", " ABC-123 ", 2)).toEqual({ kind: "av", q: "ABC-123" });
  expect(videoQuery("movie", " 夜航 ", "")).toEqual({ kind: "movie", q: "夜航" });
  expect(videoQuery("series", "夜航", 999)).toEqual({ kind: "series", q: "夜航", season: 999 });
  for (const invalid of [0, 1000, 1.5, "", NaN]) {
    expect(videoQuery("series", "夜航", invalid)).toBeNull();
  }
  expect(videoQuery("av", "  ", 1)).toBeNull();
});

it("相同编号的电影、电视剧和不同季不会互相取消，保留首个命中的订阅", () => {
  const first = { ...series, season: 1 };
  const shows = { movie, first, second: series, other: { ...series, enabled: true } };
  const index = indexSubscriptions(shows, "series");
  expect(index.size).toBe(2);
  expect(index.get(subscriptionKey(first)!)).toEqual({ id: "first", show: first });
  expect(index.get(subscriptionKey(series)!)).toEqual({ id: "second", show: series });
  expect(index.has(subscriptionKey(movie)!)).toBe(false);
});

it("来源重复、类型错误、季号错误与无标识条目不会产出重复或错误的订阅按钮", () => {
  const matches = videoMatches({ kind: "series", q: "夜航", season: 2 }, [
    movie,
    { ...series, ref: "" },
    { ...series, season: 1 },
    series,
    { ...series, title: "重名" },
  ]);
  expect(matches).toHaveLength(1);
  expect(matches[0].show).toBe(series);
  expect(videoDetails(series, true)).toBe("2026 · 第 2 季 · 共 6 集 · 测试片库 · 已暂停");
  expect(videoDetails(movie, false)).toBe("2026 · 测试片库");
  expect(videoDetails(privateVideo, false)).toBe("");
});

it("演员作品保留确认出演的各季，排除重复项、其他类型和缺失或无效季号", () => {
  const first = { ...series, season: 1 };
  const matches = videoMatches({ kind: "series" }, [
    first,
    series,
    first,
    movie,
    privateVideo,
    { ...series, season: undefined },
    { ...series, season: 0 },
  ]);
  expect(matches.map(({ show }) => show)).toEqual([first, series]);
});

it("无 ref 的旧影视条目兼容正值编号，番号只接受专属标识", () => {
  const legacy = { ...movie, bgm: 123, ref: undefined };
  const search = videoMatches({ kind: "movie", q: "夜航" }, [legacy]);
  expect(indexSubscriptions({ legacy }, "movie").get(search[0].key)?.id).toBe("legacy");
  const rows = videoMatches({ kind: "av", q: "ABC-123" }, [
    { ...privateVideo, ref: undefined, bgm: 123 },
    privateVideo,
  ]);
  expect(rows.map(({ show }) => show)).toEqual([privateVideo]);
});
