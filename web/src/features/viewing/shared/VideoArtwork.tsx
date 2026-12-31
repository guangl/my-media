import type { CatalogItem } from "../../../gen/mymedia/v1/system_pb";
import { catalogThumbnail, localArtwork } from "../../common/artwork";
import { info } from "../../libraries/fields";

export function VideoArtwork({ item, className }: { item: CatalogItem; className?: string }) {
  const art = localArtwork(info(item, item.episode && item.provider !== "av" ? "still" : "poster"));
  const thumbnail = localArtwork(catalogThumbnail(item));
  const fallback = "/art/" + item.libraryKind + ".svg";
  return (
    <img
      alt=""
      className={className}
      loading="lazy"
      src={art || thumbnail || fallback}
      referrerPolicy="no-referrer"
      onError={({ currentTarget }) => {
        if (currentTarget.getAttribute("src") !== fallback) currentTarget.src = fallback;
      }}
    />
  );
}
