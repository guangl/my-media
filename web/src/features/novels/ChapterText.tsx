import { useLayoutEffect, useRef, useState } from "react";
import type { LocalPlayerProps } from "../localMedia/player";
import { chapterPosition, resume, savePosition } from "./reading";

type Props = Pick<LocalPlayerProps, "item" | "index" | "resume" | "initial" | "report"> & {
  title: string;
  parts: string[];
  size: number;
};

export function ChapterText({
  item: { id, revision },
  index,
  resume: continuing,
  initial,
  report,
  title,
  parts,
  size,
}: Props) {
  const [start, setStart] = useState(() =>
    !continuing
      ? { part: 0, fraction: 0 }
      : initial
        ? chapterPosition(initial.fraction, parts.length)
        : resume(id, revision, index, parts.length),
  );
  const content = parts[start.part];
  const firstLine = content.split("\n", 1)[0];
  const heading = start.part === 0 && firstLine.trim() === title;
  const [percent, setPercent] = useState(0);
  const page = useRef<HTMLDivElement>(null);
  const text = useRef<HTMLDivElement>(null);

  useLayoutEffect(() => {
    const viewport = page.current!;
    let fraction = start.fraction;
    let restoredTop: number | undefined;
    let timer: number | undefined;
    const save = (immediate = false) => {
      window.clearTimeout(timer);
      savePosition(id, { revision, chapter: index, part: start.part, fraction });
      report({ index, fraction: (start.part + fraction) / parts.length }, immediate);
    };
    const flush = () => save(true);
    const restore = () => {
      const extent = viewport.scrollHeight - viewport.clientHeight;
      viewport.scrollTop = fraction * extent;
      // Browser pixel rounding during restoration must not advance the shared version.
      restoredTop = viewport.scrollTop;
      setPercent(Math.round((extent ? fraction : 1) * 100));
    };
    const scroll = () => {
      const extent = viewport.scrollHeight - viewport.clientHeight;
      if (extent <= 0 || viewport.scrollTop === restoredTop) return;
      restoredTop = undefined;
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
    window.addEventListener("pagehide", flush);
    viewport.addEventListener("scroll", scroll);
    return () => {
      observer.disconnect();
      window.removeEventListener("pagehide", flush);
      viewport.removeEventListener("scroll", scroll);
      flush();
    };
  }, [start, id, revision, index, parts.length, report]);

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
