import { expect, it } from "vitest";
import { isCoverSource } from "./coverSource";

const tmdb = "https://image.tmdb.org/t/p/w342/example01.jpg";
const tvmaze = "https://static.tvmaze.com/uploads/images/medium_portrait/123/456.jpg";
const anime = ["https://lain.bgm.tv/cover.jpg", "https://r2.anibt.net/series.jpg"];

it("电影与剧集只使用已接入来源的预览图，TVmaze 仅用于剧集", () => {
  expect(isCoverSource(tmdb, "movie")).toBe(true);
  expect(isCoverSource(tmdb, "series")).toBe(true);
  expect(isCoverSource(tvmaze, "series")).toBe(true);
  expect(isCoverSource(tvmaze, "movie")).toBe(false);
  expect(isCoverSource(anime[0], "movie")).toBe(false);
});

it("保留番剧图源并拒绝为番号向任何已知图源请求图片", () => {
  for (const url of anime) expect(isCoverSource(url)).toBe(true);
  for (const url of [tmdb, tvmaze, ...anime]) expect(isCoverSource(url, "av")).toBe(false);
  expect(isCoverSource(tmdb, "anime")).toBe(false);
  expect(isCoverSource()).toBe(false);
});

it("拒绝伪装域名、外部参数和非预览图路径", () => {
  for (const url of [
    tmdb.replace("tmdb.org", "tmdb.org.example"),
    tmdb.replace("https:", "http:"),
    tmdb + "?share=test",
    tmdb.replace("w342", "original"),
    tvmaze.replace("123", ".."),
    tvmaze.replace("medium_portrait", "original"),
  ]) {
    expect(isCoverSource(url, "series")).toBe(false);
  }
});
