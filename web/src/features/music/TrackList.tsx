import { AudioLines } from "lucide-react";
import { memo, useEffect, useRef, useState } from "react";
import type { ContentUnit } from "../../gen/mymedia/v1/system_pb";
import { Pager } from "../ui/Pager";
import { cueTime, trackBounds } from "./tracks";

const pageSize = 100;
const pageStart = (index: number) => Math.floor(index / pageSize) * pageSize;

export const TrackList = memo(function TrackList({
  units,
  duration,
  index,
  ready,
  onPlay,
}: {
  units: ContentUnit[];
  duration: number;
  index: number;
  ready: boolean;
  onPlay: (index: number) => void;
}) {
  const [offset, setOffset] = useState(() => pageStart(index));
  const list = useRef<HTMLOListElement>(null);
  useEffect(() => setOffset(pageStart(index)), [index]);
  useEffect(() => {
    const selected = list.current?.querySelector<HTMLButtonElement>('[aria-current="true"]');
    if (!list.current) return;
    // Scroll just the list. On phones the entire player and list scroll together.
    const container = list.current;
    if (!selected) container.scrollTop = 0;
    else if (container.scrollHeight > container.clientHeight) {
      const top = selected.offsetTop;
      const bottom = top + selected.offsetHeight;
      if (top < container.scrollTop || bottom > container.scrollTop + container.clientHeight) {
        container.scrollTop = top - (container.clientHeight - selected.offsetHeight) / 2;
      }
    }
  }, [index, offset]);
  return (
    <section className="musicQueue" aria-label="曲目列表">
      <div className="musicQueueTitle">
        <strong>曲目列表</strong>
        <span>
          {units.length} 首 · {cueTime(duration)}
        </span>
      </div>
      <ol start={offset + 1} ref={list}>
        {units.slice(offset, offset + pageSize).map((unit, i) => {
          const n = i + offset;
          const active = n === index;
          const title = unit.title || "曲目 " + (n + 1);
          const length = trackBounds(units, n, duration).length;
          return (
            <li key={n}>
              <button
                type="button"
                aria-current={active ? "true" : undefined}
                aria-label={`播放第 ${n + 1} 首 · ${title}`}
                disabled={!ready}
                onClick={() => onPlay(n)}
              >
                <span>{active ? <AudioLines size={18} aria-hidden /> : n + 1}</span>
                <strong title={title}>{title}</strong>
                <span>{length ? cueTime(Math.ceil(length)) : "–:––"}</span>
              </button>
            </li>
          );
        })}
      </ol>
      {units.length > pageSize && (
        <Pager
          label="曲目分页"
          offset={offset}
          pageSize={pageSize}
          total={units.length}
          onChange={setOffset}
        />
      )}
    </section>
  );
});
