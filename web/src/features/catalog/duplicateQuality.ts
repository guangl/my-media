type Track = {
  kind: "audio" | "subtitle";
  codec?: string;
  language?: string;
  title?: string;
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

// Names may be absent or generic. A match only compares stream descriptors.
function descriptor(track: Track) {
  return [
    track.kind,
    track.language || "und",
    track.title || "",
    track.codec || "",
    track.channels || 0,
    track.rate || "",
  ]
    .join("|")
    .toLowerCase();
}
export function extraTrack(file: Candidate, index: number, others: Candidate[]) {
  const tracks = file.info?.tracks;
  const peers = others.filter((p) => p.id !== file.id);
  if (!tracks?.[index] || !peers.length || peers.some((p) => !p.info?.tracks)) return false;
  const key = descriptor(tracks[index]);
  const count = (rows: Track[]) => rows.filter((t) => descriptor(t) === key).length;
  const occurrence = count(tracks.slice(0, index + 1));
  return peers.every((p) => count(p.info?.tracks ?? []) < occurrence);
}
function quality(file: Candidate, sameCodec: boolean) {
  const info = file.info;
  const tracks = info?.tracks ?? [];
  const audio = tracks.filter((t) => t.kind === "audio");
  const max = (values: number[]) => Math.max(0, ...values.filter(Number.isFinite));
  const lossless = audio.some((t) => /^(flac|alac|truehd|pcm_)/i.test(t.codec ?? ""));
  const languages = new Set(audio.map((t) => t.language).filter((l) => l && l !== "und"));
  return [
    (info?.width ?? 0) * (info?.height ?? 0),
    Number(info?.hdr === "yes"),
    Number(info?.chinese === "yes" || info?.sidecar === "yes"),
    languages.size,
    Number(lossless),
    max(audio.map((t) => t.channels ?? 0)),
    max(audio.map((t) => Number(t.rate))),
    max(audio.map((t) => Number(t.bitrate))),
    tracks.length,
    sameCodec ? Math.round((Number(file.bytes) * 8) / (info?.duration || 1) / 100000) : 0,
  ];
}

export function recommendation(files: Candidate[]) {
  const lengths = files.map((f) => f.info?.duration ?? 0);
  if (
    !files.length ||
    Math.min(...lengths) <= 0 ||
    Math.max(...lengths) - Math.min(...lengths) > 1 ||
    new Set(files.map((f) => edition(f.path))).size > 1
  )
    return;
  const valid = files.filter((f) => !f.problem);
  if (!valid.length || valid.some((f) => !f.info?.width || !f.info.height)) return;
  const sameCodec =
    !!valid[0].info?.video && valid.every((f) => f.info?.video === valid[0].info?.video);
  const options = valid.map((f) => ({ file: f, quality: quality(f, sameCodec) }));
  const labels = [
    "分辨率",
    "HDR",
    "中文字幕",
    "音轨语言覆盖",
    "无损音轨",
    "声道数",
    "采样率",
    "音频码率",
    "轨道数量",
    "同编码平均码率",
  ];
  let best = options,
    reason = "文件完整性";
  for (const [i, label] of labels.entries()) {
    if (best.length === 1) break;
    const highest = Math.max(...best.map((v) => v.quality[i]));
    best = best.filter((v) => v.quality[i] === highest);
    reason = label;
  }
  if (best.length === 1) return { id: best[0].file.id, reason };
}
export function suggestion(files: Candidate[]) {
  return recommendation(files)?.id;
}

export function describeTrack(t: Track) {
  return [
    t.kind === "audio" ? "音轨" : "字幕",
    t.title,
    t.language || "语言未知",
    t.codec,
    t.channels && t.channels + " 声道",
    t.rate && t.rate + " Hz",
    t.bitrate && Math.round(Number(t.bitrate) / 1000) + " kbps",
  ]
    .filter(Boolean)
    .join(" · ");
}
