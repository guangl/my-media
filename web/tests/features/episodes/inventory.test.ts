import { describe, expect, it } from "vitest";
import {
  episodeCode,
  filterWorks,
  missingRows,
  relationRows,
  unknownCount,
} from "../../../src/features/episodes/inventory";
import type { Episode, Season, Work } from "../../../src/features/episodes/inventory";

const gap: Episode = {
  episode: 3,
  title: "灯塔",
  summary: "再次出发",
  date: "2026-12-23",
  state: "missing",
  action: null,
};
const season: Season = {
  season: 2,
  ignored: false,
  uncertain: false,
  present: 9,
  missing: 2,
  upcoming: "2099-12-11",
  unknown: 1,
  details: [
    gap,
    { ...gap, episode: 4, state: "present", action: "expected" },
    { ...gap, episode: 5, state: "ignored", action: "ignore" },
    { ...gap, episode: 6, action: "expected", title: null, summary: null, date: null },
  ],
};
const a: Work = {
  series: "潮汐 Tide",
  year: "2024",
  muted: false,
  present: 9,
  missing: 2,
  upcoming: season.upcoming,
  seasons: [season],
  related: [{ id: "907", relation: "续作", title: "潮汐之后" }],
};
const b: Work = {
  ...a,
  year: "2025",
  missing: 0,
  upcoming: "2099-10-12",
  related: [],
  seasons: [{ ...season, missing: 0, upcoming: "2099-10-12", details: [], unknown: 0 }],
};
const c: Work = {
  ...b,
  series: "支线",
  present: 0,
  upcoming: null,
  seasons: [],
  related: a.related,
};

describe("分集核对", () => {
  it("区分同名作品和没有分集表的关联候选", () => {
    expect(filterWorks([a, b, c], "all", "  tide 2025 ")).toEqual([b]);
    expect(filterWorks([a, b, c], "related", "")).toEqual([a, c]);
    expect(filterWorks([a, b, c], "missing", "")).toEqual([a]);
    expect(filterWorks([a, b, c], "missing", "2025")).toEqual([]);
  });
  it("分别按待播日期与待核实集数筛选，不重排原始列表", () => {
    const works = [a, b, c];
    expect(filterWorks(works, "upcoming", "")).toEqual([b, a]);
    expect(filterWorks(works, "unknown", "")).toEqual([a]);
    expect(unknownCount({ ...a, seasons: [season, { ...season, season: 3, unknown: 5 }] })).toBe(6);
    expect(works).toEqual([a, b, c]);
  });
  it("导出只按最终状态计缺，手动修正后已收录或忽略的剧集不再列出", () => {
    expect([...missingRows("番剧", [a, b, c])].slice(1)).toEqual([
      ["番剧", "潮汐 Tide", "2024", "S02E03", "灯塔", "2026-12-23", "分集表", "再次出发"],
      ["番剧", "潮汐 Tide", "2024", "S02E06", "", "", "手动标记应收录", ""],
    ]);
    expect(episodeCode(103, 1260)).toBe("S103E1260");
  });
  it("保留多部作品与同一候选的关联来源", () => {
    expect([...relationRows("番剧", [a, b, c])].slice(1)).toEqual([
      ["番剧", "潮汐 Tide", "2024", "续作", "潮汐之后", "907"],
      ["番剧", "支线", "2025", "续作", "潮汐之后", "907"],
    ]);
  });
});
