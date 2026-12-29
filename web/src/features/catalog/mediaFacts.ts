import type { CatalogItem } from "../../gen/mymedia/v1/system_pb";

export function codecs(item: CatalogItem) {
  const audio = new Set(item.audioCodecs.map((value) => value.toUpperCase()));
  return [item.videoCodec.toUpperCase(), ...audio].filter(Boolean).join(" / ");
}

function runtime(seconds: number) {
  if (!(seconds > 0 && Number.isFinite(seconds))) return "";
  return [Math.floor(seconds / 3600), Math.floor(seconds / 60) % 60, Math.floor(seconds) % 60]
    .map((value) => String(value).padStart(2, "0"))
    .join(":");
}

function containerLabel(container: string, path: string) {
  const extension = path.match(/\.([^./]+)$/)?.[1];
  return (
    /^[\w-]+(?:,[\w-]+)+$/.test(container) && extension ? extension : container
  ).toUpperCase();
}

export function technicalSummary(text: string, path: string, seconds = 0) {
  return text
    .split("·")
    .map((value) => {
      const part = value.trim();
      const duration = part.match(/^(-?\d+(?:\.\d+)?|nan|inf)\s*(?:秒|s)$/i);
      if (duration) return runtime(seconds) || runtime(Number(duration[1]));
      return containerLabel(part, path);
    })
    .filter(Boolean)
    .join(" · ");
}

export function mediaFacts(item: CatalogItem) {
  const dimensions =
    item.videoWidth && item.videoHeight ? item.videoWidth + " × " + item.videoHeight : "";
  return [
    ["封装格式", containerLabel(item.container, item.path)],
    ["视频 / 音频编码", codecs(item)],
    ["时长", runtime(item.measuredSeconds)],
    ["分辨率", item.videoResolution.toUpperCase() || dimensions],
    ["动态范围", item.dynamicRange.toUpperCase()],
    ["媒体参数", technicalSummary(item.technical, item.path, item.measuredSeconds)],
  ].filter(([, value]) => value);
}
