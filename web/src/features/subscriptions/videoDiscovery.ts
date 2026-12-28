import { isFC2 } from "./people/model";
import { subscriptionKey } from "./model";
import type { Show, VideoKind } from "./model";

type Query = { kind: "av" | "movie"; q: string } | { kind: "series"; q: string; season: number };

export function validSeason(season: number | string): season is number {
  return typeof season === "number" && Number.isInteger(season) && season >= 1 && season <= 999;
}

export function videoQuery(kind: VideoKind, input: string, season: number | string): Query | null {
  const q = input.trim();
  if (!q) return null;
  if (kind !== "series") return { kind, q };
  return validSeason(season) ? { kind, q, season } : null;
}

export function videoMatches(query: Query | { kind: VideoKind }, shows: Show[]) {
  const matches = new Map<string | number, Show>();
  for (const show of shows) {
    if (show.kind !== query.kind || !show.title?.trim()) continue;
    if (query.kind === "series") {
      if ("season" in query ? (show.season ?? 1) !== query.season : !validSeason(show.season ?? ""))
        continue;
    }
    const key = subscriptionKey(show);
    if (key && !matches.has(key)) matches.set(key, show);
  }
  return [...matches].map(([key, show]) => ({ key, show }));
}

export function videoDetails(show: Show, paused: boolean) {
  if (show.credit) {
    const { date, performerCount, upcoming } = show.credit;
    return [
      isFC2(show) && "出演关联待核实",
      upcoming && "待发行",
      date || "发行日期待确认",
      performerCount ? performerCount + " 人出演" : "人数待确认",
      paused && "已暂停",
    ]
      .filter(Boolean)
      .join(" · ");
  }
  return [
    show.year || "",
    show.kind === "series" && "第 " + (show.season ?? 1) + " 季",
    show.kind === "series" && !!show.total && "共 " + show.total + " 集",
    show.source,
    paused && "已暂停",
  ]
    .filter(Boolean)
    .join(" · ");
}
