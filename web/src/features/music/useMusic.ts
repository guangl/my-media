import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import type { LocalPlayerProps } from "../localMedia/player";
import { audioPosition, resumeTime, trackAt, trackBounds, trackStart } from "./tracks";

function remember(key: string, time: number) {
  try {
    localStorage.setItem(key, String(time));
  } catch {
    // Private browsing can block storage.
  }
}

function previous(key: string) {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
}

export function useMusic({
  item,
  source,
  units,
  index,
  onIndexChange,
  resume,
  initial,
  report,
  autoPlay,
  onFinish,
}: LocalPlayerProps) {
  const storageKey = `mymedia:music:${item.id}:${item.revision}`;
  const player = useRef<HTMLAudioElement>(null);
  const active = useRef(index);
  const pendingSeek = useRef<number | null>(null);
  const latestTime = useRef<number | null>(null);
  const finished = useRef(false);
  const [duration, setDuration] = useState(item.measuredSeconds);
  const [time, setTime] = useState(() => trackStart(units[index]));
  const [ready, setReady] = useState(false);
  const [playing, setPlaying] = useState(false);
  const [waiting, setWaiting] = useState(false);
  const [error, setError] = useState("");
  const [repeat, setRepeat] = useState<"off" | "all" | "one">("off");
  const bounds = trackBounds(units, index, duration);

  const seek = useCallback((seconds: number) => {
    const audio = player.current;
    if (!audio) return;
    // Keep only the latest drag/skip while the browser is loading an earlier range.
    if (audio.seeking) pendingSeek.current = seconds;
    else {
      pendingSeek.current = null;
      if (audio.currentTime !== seconds) audio.currentTime = seconds;
    }
    latestTime.current = seconds;
    setTime(seconds);
  }, []);

  function load(audio: HTMLAudioElement) {
    const length = Number.isFinite(audio.duration) ? audio.duration : item.measuredSeconds;
    if (!(length > trackStart(units[units.length - 1]))) {
      setError("音频时长与曲目目录不符，请重新扫描文件。");
      return;
    }
    const { start, end } = trackBounds(units, index, length);
    const saved = initial ? String(initial.positionMs / 1000) : previous(storageKey);
    const target =
      latestTime.current ?? (resume ? resumeTime(saved, index === 0 ? 0 : start, end) : start);
    setDuration(length);
    seek(target);
    setReady(true);
    if (autoPlay) play();
  }

  // A track change reported by the audio clock must not seek back to the marker.
  useLayoutEffect(() => {
    if (index === active.current) return;
    active.current = index;
    if (ready) seek(trackStart(units[index]));
  }, [index, ready, seek, units]);

  useLayoutEffect(() => {
    // A fast local response can finish before Suspense commits the audio element.
    // Start only after the ref and event handlers are attached.
    const audio = player.current!;
    audio.src = source;
    return () => audio.pause();
  }, [source]);

  const persist = useCallback(
    (audio: HTMLAudioElement, immediate = false) => {
      if (audio.error || audio.readyState === 0) return;
      const seconds = finished.current
        ? trackStart(units[0])
        : (pendingSeek.current ?? audio.currentTime);
      if (!Number.isFinite(seconds) || seconds < 0) return;
      latestTime.current = seconds;
      remember(storageKey, seconds);
      // Derive both values from the same clock sample, even between timeupdate events.
      report(audioPosition(units, seconds, item.measuredSeconds), immediate);
    },
    [report, storageKey, units, item.measuredSeconds],
  );

  useLayoutEffect(() => {
    if (!ready) return;
    const audio = player.current!;
    const save = () => persist(audio, true);
    persist(audio);
    window.addEventListener("pagehide", save);
    return () => {
      window.removeEventListener("pagehide", save);
      save();
    };
  }, [persist, ready]);

  // A timeupdate can arrive several tenths of a second after a CUE boundary.
  useEffect(() => {
    if (repeat !== "one" || !playing || index === units.length - 1) return;
    const audio = player.current!;
    const remaining = bounds.end - audio.currentTime;
    if (remaining > 1) return;
    const timer = window.setTimeout(
      () => {
        if (!audio.paused && !audio.seeking && audio.currentTime >= bounds.end) seek(bounds.start);
      },
      Math.max(0, remaining * 1000 + 3),
    );
    return () => clearTimeout(timer);
  }, [repeat, playing, time, bounds.end, bounds.start, index, units.length, seek]);

  const play = useCallback(() => {
    const audio = player.current!;
    setError("");
    void audio.play().catch((reason: unknown) => {
      if (reason instanceof DOMException && reason.name === "AbortError") return;
      if (player.current === audio && !audio.error) setError("播放未能开始，请点播放重试。");
    });
  }, []);

  function pause() {
    const audio = player.current;
    if (!audio) return;
    audio.pause();
    // The queued pause event may arrive after a failed request resets the clock.
    // Take the user's exact stop position before yielding to the browser.
    if (ready && !audio.ended) persist(audio, true);
  }

  const select = useCallback(
    (next: number, startPlayback = false) => {
      active.current = next;
      seek(trackStart(units[next]));
      onIndexChange(next);
      if (startPlayback) play();
    },
    [onIndexChange, play, seek, units],
  );

  function update(audio: HTMLAudioElement) {
    if (
      !ready ||
      audio.readyState === 0 ||
      audio.ended ||
      audio.seeking ||
      audio.error ||
      pendingSeek.current !== null
    )
      return;
    const seconds = audio.currentTime;
    if (repeat === "one" && seconds >= bounds.end) {
      seek(bounds.start);
      return;
    }
    const current = trackAt(units, seconds);
    if (current !== active.current) {
      active.current = current;
      onIndexChange(current);
    }
    if (Math.floor(seconds) !== Math.floor(time)) persist(audio);
    latestTime.current = seconds;
    setTime(seconds);
  }

  function retry() {
    pendingSeek.current = null;
    setReady(false);
    setError("");
    setWaiting(false);
    player.current!.load();
  }

  return {
    player,
    ready,
    duration,
    playing,
    error,
    waiting,
    retry,
    repeat,
    setRepeat,
    select,
    seek,
    play,
    pause,
    bounds,
    time,
    events: {
      onLoadedMetadata: () => {
        if (player.current) load(player.current);
      },
      onSeeked: () => {
        if (pendingSeek.current !== null) seek(pendingSeek.current);
        else if (ready && player.current) persist(player.current);
      },
      onTimeUpdate: () => {
        if (player.current) update(player.current);
      },
      onPlay: () => setPlaying(true),
      onPlaying: () => setWaiting(false),
      onWaiting: () => setWaiting(!player.current?.paused),
      onPause: () => {
        setPlaying(false);
        setWaiting(false);
        const audio = player.current;
        if (ready && audio && !audio.ended) persist(audio, true);
      },
      onEnded: () => {
        if (!player.current?.ended) return;
        if (repeat === "off" && onFinish) {
          finished.current = true;
          persist(player.current, true);
          onFinish();
        } else select(repeat === "one" ? index : 0, repeat !== "off");
      },
      onError: () => {
        if (!player.current?.error) return;
        setPlaying(false);
        setReady(false);
        setError("无法读取音频。请检查文件是否可用，以及浏览器是否支持该音频格式。");
      },
    },
  };
}
