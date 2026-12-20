import { info, Poster } from "./Works";
import { Checkbox } from "@mantine/core";
import {
  tableFeatures,
  rowSelectionFeature,
  rowSortingFeature,
  rowPaginationFeature,
} from "@tanstack/react-table";
import type { Row } from "@tanstack/react-table";
import { useVirtualizer } from "@tanstack/react-virtual";
import type { SyntheticEvent } from "react";
import { useRef } from "react";
import type { CatalogItem } from "../../gen/mymedia/v1/system_pb";
import { states } from "./options";

export const catalogFeatures = tableFeatures({
  rowSelectionFeature,
  rowSortingFeature,
  rowPaginationFeature,
});
export function isPrivateMovie(item: CatalogItem) {
  return item.provider === "av" || item.path.startsWith("/media/.private-video/");
}

export function usesMoviePoster(item: CatalogItem, kind: string) {
  return kind === "movie" && !item.episode && !isPrivateMovie(item);
}

export function catalogImage(item: CatalogItem, kind: string) {
  const privateMovie = isPrivateMovie(item);
  const artwork = privateMovie ? info(item, "poster") : item.episode ? info(item, "still") : "";
  const episode = !privateMovie && !!item.episode;
  const remoteStill =
    episode &&
    /^https:\/\/image\.tmdb\.org\/t\/p\/(?:w\d+|original)\/[\w-]+\.(?:jpe?g|png|webp)$/i.test(
      artwork,
    );
  const preferred = artwork.startsWith("/images/posters/") || remoteStill ? artwork : "";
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

const rowHeight = 128;
export function CatalogRows({
  more,
  rows,
  grid,
  kind,
  edit,
}: {
  more: React.ReactNode;
  rows: Row<typeof catalogFeatures, CatalogItem>[];
  grid: boolean;
  kind: string;
  edit: (item: CatalogItem) => void;
}) {
  const viewport = useRef<HTMLDivElement>(null);
  const virtual = useVirtualizer({
    count: rows.length,
    enabled: !grid,
    getScrollElement: () => viewport.current,
    getItemKey: (index) => rows[index].id,
    estimateSize: () => rowHeight,
    overscan: 3,
  });

  function render(row: Row<typeof catalogFeatures, CatalogItem>, top?: number) {
    const i = row.original;
    const privateMovie = isPrivateMovie(i);
    const picture = catalogImage(i, kind);
    const number = privateMovie ? i.externalId : "";
    const title =
      number && !i.title.toUpperCase().startsWith(number.toUpperCase())
        ? number + " " + i.title
        : i.title;
    const year = info(i, "date").match(/(?:19|20)\d{2}/)?.[0];
    const episode =
      i.episode && "S" + (i.season || "1").padStart(2, "0") + " E" + i.episode.padStart(2, "0");
    const duration = Number(i.technical.match(/([0-9.]+) 秒/)?.[1]);
    const caption = [
      info(i, "episodeAirDate"),
      i.technical.match(/1080p|720p|4k|\bsd\b/i)?.[0],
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
        style={
          top === undefined ? undefined : { height: rowHeight, transform: `translateY(${top}px)` }
        }
      >
        <Checkbox
          aria-label={"选择 " + i.title}
          checked={row.getIsSelected()}
          onChange={row.getToggleSelectedHandler()}
        />
        {grid && usesMoviePoster(i, kind) ? (
          <Poster {...picture} />
        ) : privateMovie && picture.src.startsWith("/art/") ? (
          <div className="thumb episodeTile">{number || "暂无封面"}</div>
        ) : episode && picture.src.startsWith("/art/") ? (
          <div className="thumb episodeTile">{episode}</div>
        ) : (
          <img className="thumb" alt="" loading="lazy" {...picture} />
        )}
        <div style={{ flex: 1 }}>
          <button
            className="itemName"
            aria-label={[i.title, episode, info(i, "episodeTitle")].filter(Boolean).join(" ")}
            onClick={() => edit(i)}
          >
            <span>{episode ? episode + "　" + (info(i, "episodeTitle") || i.title) : title}</span>
          </button>
          <p title={i.path}>{i.path}</p>
          <p>
            {privateMovie
              ? year || caption
              : caption || i.externalId || i.technical.split(" · ")[1]}
          </p>
          {grid && info(i, "episodeSummary") && (
            <p className="episodeIntro">{info(i, "episodeSummary")}</p>
          )}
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
  if (grid)
    return (
      <>
        <div
          className={
            kind === "movie" && !rows.some((row) => isPrivateMovie(row.original))
              ? "mediaGrid workGrid"
              : "mediaGrid"
          }
        >
          {rows.map((row) => render(row))}
        </div>
        {more}
      </>
    );
  return (
    <div className="mediaList" ref={viewport} role="region" aria-label="媒体文件" tabIndex={0}>
      <div style={{ height: virtual.getTotalSize(), position: "relative" }}>
        {virtual.getVirtualItems().map((item) => render(rows[item.index], item.start))}
      </div>
      {more}
    </div>
  );
}
