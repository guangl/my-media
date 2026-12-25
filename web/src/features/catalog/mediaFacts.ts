import type { CatalogItem } from "../../gen/mymedia/v1/system_pb";

export function codecs(item: CatalogItem) {
  return [item.videoCodec, ...new Set(item.audioCodecs)].filter(Boolean).join(" / ");
}

export function mediaFacts(item: CatalogItem) {
  const seconds = item.measuredSeconds;
  const time =
    seconds > 0 && Number.isFinite(seconds)
      ? [Math.floor(seconds / 3600), Math.floor(seconds / 60) % 60, Math.floor(seconds) % 60]
          .map((value) => String(value).padStart(2, "0"))
          .join(":")
      : "";
  const extension = item.path
    .split("/")
    .pop()
    ?.match(/\.([^.]+)$/)?.[1];
  const format =
    item.container?.includes(",") && extension ? extension.toUpperCase() : item.container;
  const dimensions =
    item.videoWidth && item.videoHeight ? item.videoWidth + " × " + item.videoHeight : "";
  return [
    ["封装格式", format],
    ["视频 / 音频编码", codecs(item)],
    ["时长", time],
    ["分辨率", item.videoResolution || dimensions],
    ["动态范围", item.dynamicRange],
    ["媒体参数", item.technical],
  ].filter(([, value]) => value);
}
