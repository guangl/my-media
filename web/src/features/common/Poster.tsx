import type { CSSProperties, SyntheticEvent } from "react";

export function Poster({
  src,
  onError,
}: {
  src: string;
  onError?: (event: SyntheticEvent<HTMLImageElement>) => void;
}) {
  return (
    <span className="posterFrame">
      <img
        className="thumb"
        src={src}
        onError={onError}
        alt=""
        loading="lazy"
        onLoad={({ currentTarget: img }) => {
          const frame = img.parentElement;
          if (!frame) return;
          if (Math.abs(img.naturalWidth * 3 - img.naturalHeight * 2) > 3)
            frame.style.setProperty("--poster", "url(" + JSON.stringify(img.currentSrc) + ")");
          else frame.style.removeProperty("--poster");
        }}
      />
    </span>
  );
}

export function PosterPlaceholder({ title, tone }: { title: string; tone: number }) {
  return (
    <span className="workPlaceholder" style={{ "--tone": tone } as CSSProperties} aria-hidden>
      {title.slice(0, 2)}
    </span>
  );
}
