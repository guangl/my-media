import { useEffect, useRef } from "react";
import type { CSSProperties, SyntheticEvent } from "react";
import type { CatalogItem } from "../../gen/mymedia/v1/system_pb";

export function catalogWorkKey(library: string | undefined, work: string | undefined) {
  return ["catalog-work", library, work] as const;
}

export function info(work: CatalogItem, key: string) {
  return work.fields.find((f) => f.key === key)?.value ?? "";
}
export function seasons(work: CatalogItem) {
  return info(work, "seasons")
    .split(",")
    .filter(Boolean)
    .sort((a, b) => Number(a) - Number(b));
}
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

export function Works({
  items,
  enter,
}: {
  items: CatalogItem[];
  enter: (item: CatalogItem) => void;
}) {
  return (
    <div className="mediaGrid workGrid">
      {items.map((w) => {
        const numbers = seasons(w);
        const count = numbers.filter((n) => n !== "0").length;
        const eps = Number(info(w, "episodes"));
        const summary = [
          info(w, "year"),
          count && count + " 季",
          eps ? eps + " 集" : info(w, "files") + " 个文件",
          numbers.includes("0") && "含特别篇",
        ]
          .filter(Boolean)
          .join(" · ");
        return (
          <button type="button" key={w.workKey} className="workCard" onClick={() => enter(w)}>
            {w.thumbnail ? (
              <Poster src={w.thumbnail} />
            ) : (
              <span
                className="workPlaceholder"
                style={
                  { "--tone": Number.parseInt(w.workKey.slice(-4), 16) % 360 } as CSSProperties
                }
                aria-hidden
              >
                {w.title.slice(0, 2)}
              </span>
            )}
            <span>
              <strong title={w.title}>{w.title}</strong>
              <small>{summary}</small>
              {info(w, "missing") && (
                <small className="warn missingEpisodes" title={info(w, "missing")}>
                  缺 {info(w, "missing")}
                </small>
              )}
              {Number(info(w, "issues")) > 0 && (
                <small className="warn">{info(w, "issues")} 个文件异常</small>
              )}
            </span>
          </button>
        );
      })}
    </div>
  );
}

export function More({ load, busy, failed }: { load: () => void; busy: boolean; failed: boolean }) {
  const end = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const node = end.current;
    if (!node || busy || failed) return;
    const observer = new IntersectionObserver(
      ([entry]) => {
        if (entry?.isIntersecting) load();
      },
      { rootMargin: "220px" },
    );
    observer.observe(node);
    return () => observer.disconnect();
  }, [busy, failed, load]);
  return (
    <div ref={end} className="loadMore">
      {failed ? <button onClick={load}>加载失败，点击重试</button> : busy ? "加载中…" : null}
    </div>
  );
}
