import type { CatalogItem } from "../../gen/mymedia/v1/system_pb";
import { containerLabel, runtime } from "../common/mediaFormat";

export type Ref = Pick<CatalogItem, "id" | "revision" | "path">;
export type Version = Ref & {
  bytes: number | null;
  mbps: number | null;
  eligible: boolean;
  playable: boolean;
  manual: boolean;
  technical: string;
  info: {
    width?: number;
    height?: number;
    resolution?: string;
    hdr?: string;
    container?: string;
    duration?: number;
    range?: string;
    video?: string;
    audio?: string[];
  } | null;
};
export type Report = { versions: Version[]; preferred: string | null; recommended: string | null };

export function technicalValues(v: Version) {
  const i = v.info;
  return {
    分辨率: i?.height && i.width ? i.width + " × " + i.height : i?.resolution?.toUpperCase(),
    视频编码: i?.video?.toUpperCase(),
    动态范围: i?.range || (i?.hdr === "yes" ? "HDR" : i?.hdr === "no" ? "SDR" : undefined),
    音频编码: i?.audio?.join(" / ").toUpperCase(),
    平均码率: v.mbps != null ? v.mbps.toFixed(2) + " Mbps" : undefined,
    文件大小: v.bytes != null ? (v.bytes / 1048576).toFixed(1) + " MiB" : undefined,
    封装格式: i?.container && containerLabel(i.container, v.path),
    时长: i?.duration && i.duration > 0 ? runtime(i.duration) : undefined,
  };
}

function values(v: Version, report: Report) {
  return {
    当前条件: !v.playable ? "暂不可播放" : v.eligible ? "符合" : "超出条件或参数不足",
    设备选择:
      [report.preferred === v.id && "设备首选", report.recommended === v.id && "推荐"]
        .filter(Boolean)
        .join(" · ") || "—",
    ...technicalValues(v),
  };
}

export function comparisonRows(report: Report, left: Version, right: Version) {
  const a = values(left, report);
  const b = values(right, report);
  return (Object.keys(a) as (keyof typeof a)[]).map((label) => ({
    label,
    left: a[label] || "未知",
    right: b[label] || "未知",
    different: !!a[label] && !!b[label] && a[label] !== b[label],
  }));
}

// Keep explicit column choices across changes in device priority or response order.
export function versionPair(report: Report, item: string, selected?: [string, string]) {
  const { versions, recommended } = report;
  const left =
    versions.find((v) => v.id === selected?.[0]) ??
    versions.find((v) => v.id === item) ??
    versions[0];
  if (!left) return [undefined, undefined] as const;
  const others = versions.filter((v) => v.id !== left.id);
  const right =
    others.find((v) => v.id === selected?.[1]) ??
    others.find((v) => v.id === recommended) ??
    others[0];
  return [left, right] as const;
}
