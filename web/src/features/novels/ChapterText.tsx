import { useLayoutEffect, useRef, useState } from "react";
import { rememberUnit } from "../localMedia/player";
import type { LocalPlayerProps } from "../localMedia/player";
import { resume, savePosition } from "./reading";

type Props = Pick<LocalPlayerProps, "item" | "index" | "resume"> & {
  title: string;
  parts: string[];
  size: number;
};

export function ChapterText({
  item: { id, revision },
  index,
  resume: continuing,
  title,
  parts,
  size,
}: Props) {
  const [start, setStart] = useState(() =>
    continuing ? resume(id, revision, index, parts.length) : { part: 0, fraction: 0 },
  );
  const content = parts[start.part];
  const firstLine = content.split("\n", 1)[0];
  const heading = start.part === 0 && firstLine.trim() === title;
  const [percent, setPercent] = useState(0);
  const page = useRef<HTMLDivElement>(null);
  const text = useRef<HTMLDivElement>(null);

  useLayoutEffect(() => {
    rememberUnit({ id, revision }, index);
    const viewport = page.current!;
    let fraction = start.fraction;
    let timer: number | undefined;
    const save = () => {
      window.clearTimeout(timer);
      savePosition(id, { revision, chapter: index, part: start.part, fraction });
    };
    const restore = () => {
      const extent = viewport.scrollHeight - viewport.clientHeight;
      viewport.scrollTop = fraction * extent;
      setPercent(Math.round((extent ? fraction : 1) * 100));
    };
    const scroll = () => {
      const extent = viewport.scrollHeight - viewport.clientHeight;
      if (extent <= 0) return;
      fraction = Math.min(1, Math.max(0, viewport.scrollTop / extent));
      setPercent(Math.round(fraction * 100));
      window.clearTimeout(timer);
      timer = window.setTimeout(save, 250);
    };

    // Retain the relative position when type size or the viewport changes.
    const observer = new ResizeObserver(restore);
    observer.observe(viewport);
    observer.observe(text.current!);
    restore();
    save();
    window.addEventListener("pagehide", save);
    viewport.addEventListener("scroll", scroll);
    return () => {
      observer.disconnect();
      window.removeEventListener("pagehide", save);
      viewport.removeEventListener("scroll", scroll);
      save();
    };
  }, [start, id, revision, index]);

  return (
    <div className="novelPage">
      <div className="novelScroll" ref={page} tabIndex={0} role="region" aria-label="章节正文">
        <div className="novelText" ref={text} style={{ fontSize: size }}>
          {heading ? (
            <>
              <h3>{title}</h3>
              {content.slice(firstLine.length + 1).replace(/^(?:\r?\n)+/, "")}
            </>
          ) : (
            content
          )}
        </div>
      </div>
      {parts.length > 1 && (
        <div className="novelParts">
          <button
            type="button"
            disabled={!start.part}
            onClick={() => setStart({ part: start.part - 1, fraction: 0 })}
          >
            上一段
          </button>
          <span aria-live="polite">
            本章 {start.part + 1} / {parts.length} 段
          </span>
          <button
            type="button"
            disabled={start.part + 1 === parts.length}
            onClick={() => setStart({ part: start.part + 1, fraction: 0 })}
          >
            下一段
          </button>
        </div>
      )}
      <div
        className="novelProgress"
        role="progressbar"
        aria-label="本章阅读进度"
        aria-valuenow={Math.round((start.part * 100 + percent) / parts.length)}
      >
        <div style={{ width: (start.part * 100 + percent) / parts.length + "%" }} />
      </div>
    </div>
  );
}
