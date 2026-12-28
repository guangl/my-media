import { memo, useState } from "react";
import { Button, UnstyledButton } from "@mantine/core";
import { Check, Pause, Plus } from "lucide-react";
import { Poster, PosterPlaceholder } from "../common/Poster";
import { Cover } from "./Cover";
import { isCoverSource } from "./coverSource";
import { displayTitle } from "./model";
import type { Kind, Show } from "./model";

export const SearchResult = memo(function SearchResult({
  show: s,
  kind,
  wall,
  clock,
  calendar,
  existing,
  pending,
  busy,
  toggle,
}: {
  show: Show;
  kind: Kind;
  wall: boolean;
  clock?: string;
  calendar: boolean;
  existing?: Show;
  pending: boolean;
  busy: boolean;
  toggle: (show: Show) => void;
}) {
  const show = { ...s, kind };
  const title = displayTitle(s.title);
  const action = (existing ? "取消订阅 " : "订阅 ") + title;

  if (!calendar)
    return (
      <div className="subResult">
        <UnstyledButton
          className="subWork"
          type="button"
          disabled={pending}
          onClick={() => toggle(show)}
        >
          <Cover kind={kind} image={s.image} />
          <strong>{title}</strong>
        </UnstyledButton>
        <Button
          variant="subtle"
          size="compact-sm"
          aria-label={action}
          disabled={pending}
          loading={busy}
          onClick={() => toggle(show)}
        >
          {existing ? "取消订阅" : "订阅"}
        </Button>
      </div>
    );

  const time = s.airTime
    ? (wall && s.day ? "周" + "一二三四五六日"[s.day - 1] + " " : "") + s.airTime
    : "待公布";
  return (
    <div className="subResult calendarTile">
      <UnstyledButton
        className="workCard"
        type="button"
        aria-pressed={!!existing}
        aria-label={action}
        title={action}
        disabled={pending}
        onClick={() => toggle(show)}
      >
        <span className="airArt">
          <CalendarCover key={JSON.stringify([show.poster, show.image])} show={show} />
          <span className="airSticker">{time}</span>
          <span className="subMark" aria-hidden>
            {busy ? (
              "…"
            ) : existing ? (
              existing.enabled ? (
                <Check size={19} />
              ) : (
                <Pause size={17} />
              )
            ) : (
              <Plus size={19} />
            )}
          </span>
        </span>
        <span className="airDetails">
          <strong title={title}>{title}</strong>
          {s.originalTitle && s.originalTitle !== title && (
            <small className="airOriginal">{s.originalTitle}</small>
          )}
          <small>
            {s.episode ? "第" + s.episode + "集" : s.total ? "共" + s.total + "集" : "集数待定"}
          </small>
          <small
            className="airStatus"
            data-active={existing?.enabled || (!!clock && !!s.airTime && s.airTime <= clock)}
          >
            {existing
              ? existing.enabled
                ? "已订阅"
                : "已暂停"
              : !s.airTime
                ? "时间未定"
                : clock && s.airTime <= clock
                  ? "已播出"
                  : wall
                    ? "未订阅"
                    : "待播出"}
          </small>
        </span>
      </UnstyledButton>
    </div>
  );
});

function CalendarCover({ show }: { show: Show }) {
  const [attempt, setAttempt] = useState(0);
  const sources = [show.poster, show.image].filter(
    (url, index, all) => isCoverSource(url) && all.indexOf(url) === index,
  );
  const src = sources[attempt];
  return src ? (
    <Poster src={src} onError={() => setAttempt(attempt + 1)} />
  ) : (
    <PosterPlaceholder title={displayTitle(show.title)} tone={(show.bgm * 137) % 360} />
  );
}
