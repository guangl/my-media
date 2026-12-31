import {
  ListMusic,
  Music2,
  Pause,
  Play,
  Repeat,
  Repeat1,
  SkipBack,
  SkipForward,
} from "lucide-react";
import { useCallback, useState } from "react";
import { localArtwork } from "../common/artwork";
import type { LocalPlayerProps } from "../localMedia/player";
import { Notice } from "../ui/Notice";
import { ValueSlider } from "../ui/ValueSlider";
import { TrackList } from "./TrackList";
import { Volume } from "./Volume";
import { cueTime, trackStep } from "./tracks";
import { useMusic } from "./useMusic";
import "./music.css";

const modes = {
  off: { label: "顺序播放", icon: ListMusic, next: "all" },
  all: { label: "列表循环", icon: Repeat, next: "one" },
  one: { label: "单曲循环", icon: Repeat1, next: "off" },
} as const;

export function MusicPlayer(props: LocalPlayerProps) {
  if (!props.units[props.index])
    return <Notice kind="error">未找到这首曲目，请重新打开目录。</Notice>;
  return <AudioSession key={props.source} {...props} />;
}

function AudioSession(props: LocalPlayerProps) {
  const { item, units, index, onPreviousFile, onFinish } = props;
  const {
    player,
    events,
    playing,
    waiting,
    ready,
    error,
    retry,
    duration,
    time,
    bounds,
    play,
    seek,
    select,
    repeat,
    setRepeat,
  } = useMusic(props);
  const [noCover, setNoCover] = useState(false);
  const cover = !noCover && localArtwork(item.thumbnail);
  const title = units[index].title || "曲目 " + (index + 1);
  const { icon: Mode, next } = modes[repeat];
  const modeLabel = (mode: keyof typeof modes) =>
    mode === "all" && (onPreviousFile || onFinish) ? "文件循环" : modes[mode].label;
  const elapsed = Math.max(0, time - bounds.start);
  const playTrack = useCallback((next: number) => select(next, true), [select]);
  const state = !ready ? "正在载入" : waiting ? "缓冲中" : playing ? "正在播放" : "已暂停";
  const hasQueue = units.length > 1;
  const wrap = repeat === "all";

  const back = trackStep(index - 1, units.length, wrap, onPreviousFile);
  const forward = trackStep(index + 1, units.length, wrap, onFinish);

  function step(target: ReturnType<typeof trackStep>) {
    if (!target) return;
    if (target.changeFile) {
      player.current?.pause();
      target.changeFile();
    } else select(target.index);
  }

  return (
    <div className="musicPlayer" data-queue={hasQueue || undefined}>
      <audio ref={player} preload="metadata" {...events} />
      <div className="musicDeck">
        {cover ? (
          <img className="musicCover" src={cover} alt="" onError={() => setNoCover(true)} />
        ) : (
          <div className="musicRecord" aria-hidden>
            <Music2 />
          </div>
        )}
        <div className="musicStatus">
          {error ? "播放异常" : state}
          {hasQueue && ` · ${index + 1} / ${units.length}`}
        </div>
        <h2 title={title}>{title}</h2>
        {error && (
          <Notice kind="error" action={ready ? undefined : { label: "重新载入", onClick: retry }}>
            {error}
          </Notice>
        )}
        <div className="musicSeek">
          <span>{cueTime(elapsed)}</span>
          <ValueSlider
            min={0}
            max={Math.max(0, bounds.length - 0.001)}
            step={0.1}
            value={elapsed}
            label="曲目进度"
            unit="秒"
            readout={false}
            disabled={!ready}
            onChange={(seconds) => seek(bounds.start + seconds)}
          />
          <span>{bounds.length ? cueTime(Math.ceil(bounds.length)) : "–:––"}</span>
        </div>
        <div className="musicTransport">
          <button
            type="button"
            aria-label="上一首"
            disabled={!ready || !back}
            onClick={() => step(back)}
          >
            <SkipBack aria-hidden />
          </button>
          <button
            type="button"
            className="musicPlay"
            aria-label={playing ? "暂停" : "播放"}
            disabled={!ready}
            onClick={() => (playing ? player.current!.pause() : play())}
          >
            {playing ? <Pause aria-hidden /> : <Play aria-hidden />}
          </button>
          <button
            type="button"
            aria-label="下一首"
            disabled={!ready || !forward}
            onClick={() => step(forward)}
          >
            <SkipForward aria-hidden />
          </button>
        </div>
        <div className="musicSettings">
          <button type="button" title={"切换到" + modeLabel(next)} onClick={() => setRepeat(next)}>
            <Mode size={18} aria-hidden />
            {modeLabel(repeat)}
          </button>
          <Volume player={player} />
        </div>
      </div>
      {hasQueue && (
        <TrackList
          units={units}
          index={index}
          duration={duration}
          ready={ready}
          onPlay={playTrack}
        />
      )}
    </div>
  );
}
