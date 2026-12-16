type Track = {
  kind: "audio" | "subtitle";
  codec?: string;
  language?: string;
  channels?: number;
  rate?: string;
  bitrate?: string;
};
export type Candidate = {
  id: string;
  revision: string;
  series: string;
  year: string;
  path: string;
  inode: string;
  links: number | null;
  bytes: string;
  allocated?: string | null;
  problem: string;
  info?: {
    resolution?: string;
    width?: number;
    height?: number;
    duration?: number;
    video?: string;
    hdr?: string;
    audio?: string[];
    tracks?: Track[];
    chinese?: string;
    sidecar?: string;
  };
};

export function edition(path: string) {
  return (
    path
      .match(
        /导演剪辑|加长版?|剧场版|院线版|未删减|director['’]?s[ ._-]*cut|extended|theatrical|unrated|uncut/i,
      )?.[0]
      .toLowerCase() ?? ""
  );
}

export function suggestion(files: Candidate[]) {
  const lengths = files.map((f) => f.info?.duration ?? 0);
  if (
    Math.min(...lengths) <= 0 ||
    Math.max(...lengths) - Math.min(...lengths) > 1 ||
    new Set(files.map((f) => edition(f.path))).size > 1
  )
    return;
  const valid = files.filter((f) => !f.problem && f.info?.width && f.info.height);
  if (!valid.length || files.some((f) => !f.problem && (!f.info?.width || !f.info.height))) return;
  const pixels = (f: Candidate) => (f.info?.width ?? 0) * (f.info?.height ?? 0);
  const sorted = valid.sort((a, b) => pixels(b) - pixels(a));
  if (sorted.length > 1 && pixels(sorted[0]) === pixels(sorted[1])) return;
  return sorted[0].id;
}

export function describeTrack(t: Track) {
  return [
    t.kind === "audio" ? "音轨" : "字幕",
    t.language || "语言未知",
    t.codec,
    t.channels && t.channels + " 声道",
    t.rate && t.rate + " Hz",
    t.bitrate && Math.round(Number(t.bitrate) / 1000) + " kbps",
  ]
    .filter(Boolean)
    .join(" · ");
}
