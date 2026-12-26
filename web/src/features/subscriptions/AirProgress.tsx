import type { ReactNode } from "react";
import { isCoverSource } from "./coverSource";
import { displayTitle } from "./model";
import type { Show } from "./model";

export function AirProgress({
  rows,
  clock,
  today,
  next,
  action,
}: {
  rows: Show[];
  clock: string;
  today: boolean;
  next?: Show;
  action: ReactNode;
}) {
  const time = (t: string) => Number(t.slice(0, 2)) * 60 + Number(t.slice(3));
  const known = rows.flatMap((s) => (s.airTime ? [s.airTime] : []));
  const current = today ? time(clock) : 0;
  const start = Math.floor(current / 360) * 360;
  const end = start + 360;
  const played = known.filter((t) => today && t <= clock).length;
  const points = [...new Set(known)].filter((t) => time(t) >= start && time(t) < end);
  let lastLabel = -Infinity;
  const marked = new Set(
    points.filter((t) => {
      if (time(t) - lastLabel < 50) return false;
      lastLabel = time(t);
      return true;
    }),
  );
  const hour = (m: number) => String(m / 60).padStart(2, "0") + ":00";
  return (
    <div className="airProgress">
      <div>
        <small>北京时间</small>
        <time>{clock}</time>
        <small>
          已播 {played} · 待播 {known.length - played} · 时间未定 {rows.length - known.length}
        </small>
      </div>
      {today && (
        <div className="airTimeline">
          <small>
            {hour(start)} – {hour(end)}
          </small>
          <div>
            <i style={{ width: (current - start) / 3.6 + "%" }} />
            {points.map((t) => (
              <span
                key={t}
                title={t}
                data-label={marked.has(t) ? t : undefined}
                style={{ left: (time(t) - start) / 3.6 + "%" }}
                data-played={t <= clock}
              />
            ))}
            <strong style={{ left: (current - start) / 3.6 + "%" }} title={clock} />
          </div>
        </div>
      )}
      {next ? (
        <div className="airNext">
          {isCoverSource(next.image) && (
            <img src={next.image} alt="" referrerPolicy="no-referrer" />
          )}
          <div>
            <small>
              下一部 · {next.airTime}
              {today && " · " + (time(next.airTime!) - current) + " 分钟后"}
            </small>
            <strong>{displayTitle(next.title)}</strong>
            {next.episode && <small>第{next.episode}集</small>}
          </div>
          {action}
        </div>
      ) : (
        <small>{known.length ? "已公布的场次已播完" : "播出时间待公布"}</small>
      )}
    </div>
  );
}
