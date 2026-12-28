import { useState } from "react";
import { Film, Image as Artwork, LockKeyhole, Tv } from "lucide-react";
import { isCoverSource } from "./coverSource";
import type { Kind } from "./model";

export function Cover({ image, kind }: { image?: string; kind: Kind }) {
  const [failed, setFailed] = useState<string>();
  const Fallback =
    kind === "av" ? LockKeyhole : kind === "movie" ? Film : kind === "series" ? Tv : Artwork;
  return (
    <span className="subCover" aria-hidden>
      {image !== failed && isCoverSource(image, kind) ? (
        <img
          alt=""
          data-jacket={kind === "av" || undefined}
          referrerPolicy="no-referrer"
          loading="lazy"
          src={image}
          onError={() => setFailed(image)}
        />
      ) : (
        <Fallback size={17} />
      )}
    </span>
  );
}
