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
  edition?: string;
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

const reasons = new Map([
  ["integrity", "文件完整性"],
  ["resolution", "分辨率"],
  ["hdr", "HDR"],
  ["chinese_subtitles", "中文字幕"],
  ["audio_languages", "音轨语言覆盖"],
  ["lossless", "无损音轨"],
  ["channels", "声道数"],
  ["sample_rate", "采样率"],
  ["audio_bitrate", "音频码率"],
  ["track_count", "轨道数量"],
  ["average_bitrate", "同编码平均码率"],
]);

export function keepLabel(reason: string) {
  const label = reasons.get(reason);
  return label ? "建议保留 · " + label : "建议保留";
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
