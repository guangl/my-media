import type { CatalogItem } from "../../gen/mymedia/v1/system_pb";
import { containerLabel, runtime, technicalSummary } from "../common/mediaFormat";

export function codecs(item: CatalogItem) {
  const audio = new Set(item.audioCodecs.map((value) => value.toUpperCase()));
  return [item.videoCodec.toUpperCase(), ...audio].filter(Boolean).join(" / ");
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
