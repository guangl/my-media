import { Group } from "@mantine/core";
import type { CatalogItem, Library } from "../../gen/mymedia/v1/system_pb";
import { info } from "../libraries/fields";
import { CaptionEvidence } from "../subtitles/SubtitleJobs";
import { Notice } from "../ui/Notice";
import { localArtwork } from "../common/artwork";
import { catalogImage, usesNumberedJacket, usesMoviePoster } from "./CatalogRows";
import { Contents } from "./Contents";

export function MediaSummary({
  lib,
  item,
  local,
  standalone,
}: {
  lib: Library;
  item: CatalogItem;
  local: boolean;
  standalone: boolean;
}) {
  if (local && item.state === "indexed") {
    return (
      <div className="mediaSummary">
        <Contents key={item.id + item.revision} lib={lib} item={item} />
        {info(item, "summary") && <p className="mediaSynopsis">{info(item, "summary")}</p>}
      </div>
    );
  }
  return (
    <div className="mediaSummary">
      <div className="mediaHero" data-poster={usesMoviePoster(item, lib.kind) || undefined}>
        <img
          className="still"
          data-jacket={usesNumberedJacket(item) || undefined}
          {...catalogImage(item, lib.kind)}
          alt=""
        />
        <div>
          <h3>{standalone && usesNumberedJacket(item) ? item.title : "媒体信息"}</h3>
          <dl className="mediaFacts">
            {[
              [
                standalone ? "上映日期" : "播出日期",
                info(item, standalone ? "date" : "episodeAirDate"),
              ],
              ["时长", item.measuredSeconds ? Math.round(item.measuredSeconds / 60) + " 分钟" : ""],
              ["画质", item.videoResolution?.toUpperCase()],
              [
                "中文字幕",
                (
                  {
                    track: "可切换",
                    hard: "内嵌画面",
                    missing: "缺失",
                  } as Record<string, string>
                )[item.chineseSubtitles],
              ],
              ["类型", info(item, "genres")],
              ["演员", info(item, "actors")],
              ["制作公司", info(item, "companies")],
            ].map(
              ([label, value]) =>
                value && (
                  <div key={label}>
                    <dt>{label}</dt>
                    <dd>{value}</dd>
                  </div>
                ),
            )}
          </dl>
          {!local && ["unknown", "hard"].includes(item.chineseSubtitles) && (
            <CaptionEvidence library={lib.id} item={item} />
          )}
          {!item.refreshFailed &&
            item.reason &&
            ["held", "error", "missing", "offline"].includes(item.state) && (
              <Notice kind="warning">{item.reason}</Notice>
            )}
        </div>
      </div>
      {info(item, standalone ? "summary" : "episodeSummary") && (
        <div className="mediaSynopsis">
          <h3>简介</h3>
          <p>{info(item, standalone ? "summary" : "episodeSummary")}</p>
        </div>
      )}
      {!local && (
        <Group gap="sm" align="flex-start">
          {(
            [
              ["poster", "作品海报"],
              ["seasonPoster", "季海报"],
              ["backdrop", "背景图"],
              ["landscape", "横版封面"],
              ["still", "剧照"],
            ] as const
          ).map(([key, label]) => {
            const src = localArtwork(info(item, key));
            if (
              !src ||
              (key === "still" && item.episode) ||
              (key === "seasonPoster" && src === localArtwork(info(item, "poster")))
            )
              return null;
            return (
              <a key={key} href={src} target="_blank" rel="noreferrer">
                <img
                  loading="lazy"
                  src={src}
                  alt={label}
                  style={{
                    display: "block",
                    height: 100,
                    maxWidth: 180,
                    objectFit: "contain",
                    borderRadius: 6,
                  }}
                  onError={(e) => {
                    e.currentTarget.hidden = true;
                  }}
                />
                <small>{label}</small>
              </a>
            );
          })}
        </Group>
      )}
    </div>
  );
}
