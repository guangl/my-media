import { codecs } from "./mediaFacts";
import { localArtwork } from "../common/artwork";
import { info } from "../libraries/fields";
import { Poster } from "../common/Poster";
import { Checkbox, UnstyledButton } from "@mantine/core";
import { tableFeatures, rowSelectionFeature, rowPaginationFeature } from "@tanstack/react-table";
import type { Row } from "@tanstack/react-table";
import type { SyntheticEvent } from "react";

import type { CatalogItem } from "../../gen/mymedia/v1/system_pb";
import { localOnly, states } from "../libraries/options";

export const catalogFeatures = tableFeatures({
  rowSelectionFeature,

  rowPaginationFeature,
});
export function usesNumberedJacket(item: CatalogItem) {
  return item.provider === "av";
}

export function usesMoviePoster(item: CatalogItem, kind: string) {
  return kind === "movie" && !item.episode && !usesNumberedJacket(item);
}

export function catalogImage(item: CatalogItem, kind: string) {
  const privateMovie = usesNumberedJacket(item);
  const artwork = privateMovie ? info(item, "poster") : item.episode ? info(item, "still") : "";
  const episode = !privateMovie && !!item.episode;
  const preferred = localArtwork(artwork);
  // A series poster is not an episode still. Only fall back to an extracted frame.
  const thumbnail = episode && !item.thumbnail.startsWith("/images/catalog/") ? "" : item.thumbnail;
  const fallback = (!privateMovie && thumbnail) || "/art/" + kind + ".svg";
  return {
    referrerPolicy: "no-referrer" as const,
    src: preferred || fallback,
    onError: (event: SyntheticEvent<HTMLImageElement>) => {
      const image = event.currentTarget;
      if (image.getAttribute("src") !== fallback) image.src = fallback;
    },
  };
}

export function CatalogRows({
  more,
  cards,
  rows,
  kind,
  edit,
}: {
  more: React.ReactNode;
  cards?: React.ReactNode;
  rows: Row<typeof catalogFeatures, CatalogItem>[];
  kind: string;
  edit: (item: CatalogItem) => void;
}) {
  function render(row: Row<typeof catalogFeatures, CatalogItem>) {
    const i = row.original;
    const privateMovie = usesNumberedJacket(i);
    const picture = catalogImage(i, kind);
    const number = privateMovie ? i.externalId : "";
    const title =
      number && !i.title.toUpperCase().startsWith(number.toUpperCase())
        ? number + " " + i.title
        : i.title;
    const year = info(i, "date").match(/(?:19|20)\d{2}/)?.[0];
    const episode =
      i.episode && "S" + (i.season || "1").padStart(2, "0") + " E" + i.episode.padStart(2, "0");
    const duration = i.measuredSeconds;
    const caption = [
      info(i, "episodeAirDate"),
      i.videoResolution.toUpperCase(),
      duration ? Math.round(duration / 60) + " 分钟" : "",
      i.state === "queued" ? "等待采集" : i.state === "running" ? "正在采集" : "",
    ]
      .filter(Boolean)
      .join(" · ");
    return (
      <div
        className={privateMovie ? "line media jacket" : "line media"}
        key={row.id}
        data-item-id={row.id}
      >
        <Checkbox
          aria-label={"选择 " + i.title}
          checked={row.getIsSelected()}
          onChange={row.getToggleSelectedHandler()}
        />
        {usesMoviePoster(i, kind) ? (
          <Poster {...picture} />
        ) : privateMovie && picture.src.startsWith("/art/") ? (
          <div className="thumb episodeTile">{number || "暂无封面"}</div>
        ) : episode && picture.src.startsWith("/art/") ? (
          <div className="thumb episodeTile">{episode}</div>
        ) : (
          <img className="thumb" alt="" loading="lazy" {...picture} />
        )}
        <div style={{ flex: 1 }}>
          <UnstyledButton
            type="button"
            className="itemName"
            aria-label={[i.title, episode, info(i, "episodeTitle")].filter(Boolean).join(" ")}
            onClick={() => edit(i)}
          >
            <span>{episode ? episode + "　" + (info(i, "episodeTitle") || i.title) : title}</span>
          </UnstyledButton>
          <p title={i.path}>{i.path}</p>
          <p>
            {localOnly(kind)
              ? i.technical
              : privateMovie
                ? year || caption
                : caption || i.externalId || codecs(i)}
          </p>
          {info(i, "episodeSummary") && <p className="episodeIntro">{info(i, "episodeSummary")}</p>}
          {(["error", "held", "missing", "offline"].includes(i.state) ||
            (!i.playable && i.state !== "indexed")) && (
            <span className="warn">
              {states[i.state]} {i.reason}
            </span>
          )}
        </div>
      </div>
    );
  }

  return (
    <>
      <div
        role="region"
        aria-label="媒体文件"
        className={
          kind === "movie" && !rows.some((row) => usesNumberedJacket(row.original))
            ? "mediaGrid workGrid"
            : "mediaGrid"
        }
      >
        {cards}
        {rows.map((row) => render(row))}
      </div>
      {more}
    </>
  );
}
