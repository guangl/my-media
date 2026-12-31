export type Episode = {
  episode: number;
  title: string | null;
  summary: string | null;
  date: string | null;
  state: "missing" | "ignored" | "present" | "upcoming" | "unknown";
  action: "expected" | "ignore" | "present" | null;
};

type Counts = {
  present: number;
  missing: number;
  upcoming: string | null;
};

export type Season = Counts & {
  season: number;
  uncertain: boolean;
  ignored: boolean;
  unknown: number;
  details: Episode[];
};

export type Work = Counts & {
  series: string;
  year: string;
  muted: boolean;
  seasons: Season[];
  related: { id: string; title: string; relation: string }[];
};

export const scopes = [
  { value: "missing", label: "有缺集" },
  { value: "unknown", label: "待核实" },
  { value: "upcoming", label: "待播" },
  { value: "related", label: "关联作品" },
  { value: "all", label: "全部" },
] as const;
export type Scope = (typeof scopes)[number]["value"];

export function filterWorks(works: Work[], scope: Scope, query: string) {
  const text = query.trim().toLowerCase();
  const matches = works.filter((work) => {
    if (scope === "missing" && !work.missing) return false;
    if (scope === "unknown" && !work.seasons.some((s) => s.unknown > 0)) return false;
    if (scope === "upcoming" && !work.upcoming) return false;
    if (scope === "related" && !work.related.length) return false;
    return (work.series + " " + work.year).toLowerCase().includes(text);
  });
  if (scope === "upcoming") {
    matches.sort((a, b) => (a.upcoming ?? "").localeCompare(b.upcoming ?? ""));
  }
  return matches;
}

export function unknownCount(work: Work) {
  return work.seasons.reduce((sum, season) => sum + season.unknown, 0);
}

export function episodeCode(season: number, episode: number) {
  return "S" + String(season).padStart(2, "0") + "E" + String(episode).padStart(2, "0");
}

// A manual override stays in details even after a file arrives. Only the reconciled state counts.
export function missingEpisodes(season: Season) {
  return season.details.filter((ep) => ep.state === "missing");
}

export function* missingRows(library: string, works: Work[]) {
  yield ["媒体库", "作品", "年份", "季集", "分集名称", "播出日期", "核对依据", "简介"];
  for (const work of works) {
    for (const season of work.seasons) {
      for (const ep of missingEpisodes(season)) {
        yield [
          library,
          work.series,
          work.year,
          episodeCode(season.season, ep.episode),
          ep.title ?? "",
          ep.date ?? "",
          ep.action === "expected" ? "手动标记应收录" : "分集表",
          ep.summary ?? "",
        ];
      }
    }
  }
}

export function* relationRows(library: string, works: Work[]) {
  yield ["媒体库", "作品", "年份", "关系", "待核对作品", "Bangumi 编号"];
  for (const work of works) {
    for (const entry of work.related) {
      yield [library, work.series, work.year, entry.relation, entry.title, entry.id];
    }
  }
}
