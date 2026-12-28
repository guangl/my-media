import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, it } from "vitest";
import { Cover } from "../../../src/features/subscriptions/Cover";
import { isCoverSource, subscriptionCover } from "../../../src/features/subscriptions/coverSource";

const tmdb = "https://image.tmdb.org/t/p/w342/example01.jpg";
const tvmaze = "https://static.tvmaze.com/uploads/images/medium_portrait/123/456.jpg";
const anime = ["https://lain.bgm.tv/cover.jpg", "https://r2.anibt.net/series.jpg"];

it("只有番号订阅封面使用媒体库的封套裁剪", () => {
  const image = "/images/posters/" + "a".repeat(64) + "-480-q82-v1.webp";
  for (const kind of ["av", "movie", "series", "anime"] as const) {
    const html = renderToStaticMarkup(createElement(Cover, { image, kind }));
    expect(html).toContain("<img");
    expect(html.includes("data-jacket")).toBe(kind === "av");
  }
});

it("电影与剧集只使用已接入来源的预览图，TVmaze 仅用于剧集", () => {
  expect(isCoverSource(tmdb, "movie")).toBe(true);
  expect(isCoverSource(tmdb, "series")).toBe(true);
  expect(isCoverSource(tvmaze, "series")).toBe(true);
  expect(isCoverSource(tvmaze, "movie")).toBe(false);
  expect(isCoverSource(anime[0], "movie")).toBe(false);
});

it("保留番剧图源并拒绝为番号向外部图源请求图片", () => {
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

it("电影与番号优先使用已入库封面，未入库时使用预取封面", () => {
  const image = "/images/posters/" + "a".repeat(64) + "-1440-q90-v1.webp";
  const poster = image.replace("1440-q90", "480-q82");
  const preparation = { metadata: "已获取", details: { poster } };
  for (const kind of ["movie", "av"] as const) {
    expect(isCoverSource(image, kind)).toBe(true);
    expect(isCoverSource(poster, kind)).toBe(true);
    expect(isCoverSource(image + "/../secret", kind)).toBe(false);
  }
  expect(subscriptionCover({ image, preparation })).toBe(image);
  expect(subscriptionCover({ image: "", preparation })).toBe(poster);
});
