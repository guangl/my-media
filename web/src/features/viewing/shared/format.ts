import type { CatalogItem } from "../../../gen/mymedia/v1/system_pb";
import { info } from "../../libraries/fields";

export function formatTime(seconds: number) {
  const value = Number.isFinite(seconds) && seconds > 0 ? Math.floor(seconds) : 0;
  const hours = Math.floor(value / 3600);
  const pair = (part: number) => String(part).padStart(2, "0");
  return (hours ? hours + ":" : "") + pair(Math.floor(value / 60) % 60) + ":" + pair(value % 60);
}

export function videoTitle(item: CatalogItem) {
  const name = item.title || item.series || item.path.split("/").at(-1) || "未命名视频";
  if (!item.episode) return name;
  const number = "S" + (item.season || "1").padStart(2, "0") + " E" + item.episode.padStart(2, "0");
  const episode = info(item, "episodeTitle");
  return [name, number, episode !== name && episode].filter(Boolean).join(" · ");
}
