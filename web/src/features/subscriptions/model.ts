export const labels = {
  anime: "番剧",
  movie: "电影",
  series: "电视剧",
  novel: "小说",
  comic: "漫画",
  music: "音乐",
};
export type Kind = keyof typeof labels;
export type Show = {
  image?: string;
  poster?: string;
  updated?: number;
  kind: Kind;
  title: string;
  originalTitle?: string;
  bgm: number;
  day: number;
  airTime?: string;
  episode?: number;
  total?: number;
  enabled: boolean;
};
type Job = {
  title: string;
  state: string;
  progress: number;
  at: number;
  tag: string;
  error?: string;
  path?: string;
  speed?: number;
};
export type Item = {
  id: string;
  title: string;
  image: string;
  typeName: string;
  kind: Kind;
  status: string;
  progress: string;
  updated: number;
  enabled: boolean;
};
export function filterItems(items: Item[], text: string, type: string, status: string) {
  return items.filter(
    (r) =>
      (!type || type === r.typeName) &&
      (!status || status === r.status) &&
      r.title.toLowerCase().includes(text.trim().toLowerCase()),
  );
}
export type Snapshot = {
  downloader?:
    | { connected: false }
    | { connected: true; version: string; total: number; downloading: number }
    | null;
  anibt?: {
    connected: boolean;
    at?: number;
    matched?: number;
    added?: number;
    skipped?: number;
    error?: string;
  };
  items: Item[];
  kinds: Kind[];
  preview: boolean;
  live: boolean;
  interval: number;
  shows: Record<string, Show>;
  jobs: Record<string, Job>;
  events: { at: number; text: string }[];
};
export function displayTitle(title: string) {
  return title.replace(/(?<=\S)(?:\s*[（(]\d{4}[）)]|\s*\[tmdbid=\d+\])+$/u, "");
}

export function airSchedule(now: number) {
  const base = new Date(now + 8 * 3600000);
  const days = Array.from({ length: 7 }, (_, i) => {
    const d = new Date(+base + i * 86400000);
    const weekday = d.getUTCDay() || 7;
    return {
      weekday,
      label: "周" + "一二三四五六日"[weekday - 1],
      date: d.toISOString().slice(5, 10).replace("-", "/"),
    };
  });
  const quarter = base.getUTCFullYear() * 4 + Math.floor(base.getUTCMonth() / 3);
  return {
    days,
    quarter,
    clock: base.toISOString().slice(11, 16),
    date: base.toISOString().slice(0, 10),
  };
}
export function quarterTitle(key: number) {
  return Math.floor(key / 4) + " " + "冬春夏秋"[key % 4] + "季";
}
