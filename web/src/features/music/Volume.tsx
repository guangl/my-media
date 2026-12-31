import { Volume2, VolumeX } from "lucide-react";
import { useLayoutEffect, useState } from "react";
import type { RefObject } from "react";
import { ValueSlider } from "../ui/ValueSlider";

const key = "mymedia:music:volume";

export function Volume({ player }: { player: RefObject<HTMLAudioElement | null> }) {
  const [volume, setVolume] = useState(100);
  const [muted, setMuted] = useState(false);
  const [systemVolume, setSystemVolume] = useState(false);

  useLayoutEffect(() => {
    const audio = player.current!;
    function sync() {
      setVolume(Math.round(audio.volume * 100));
      setMuted(audio.muted);
      try {
        sessionStorage.setItem(key, JSON.stringify({ volume: audio.volume, muted: audio.muted }));
      } catch {
        // The controls still work when storage is disabled.
      }
    }
    try {
      const saved = JSON.parse(sessionStorage.getItem(key) ?? "{}");
      audio.muted = saved.muted === true;
      if (Number.isFinite(saved.volume) && saved.volume >= 0 && saved.volume <= 1) {
        audio.volume = saved.volume;
      }
    } catch {
      // Keep device defaults when the stored value cannot be read.
    }
    sync();
    audio.addEventListener("volumechange", sync);
    return () => audio.removeEventListener("volumechange", sync);
  }, [player]);

  function changeVolume(percent: number) {
    const audio = player.current!;
    audio.muted = false;
    audio.volume = percent / 100;
    // Some mobile browsers leave output volume under device control.
    if (Math.round(audio.volume * 100) !== percent) setSystemVolume(true);
  }

  return (
    <>
      <button
        type="button"
        aria-label={muted || !volume ? "取消静音" : "静音"}
        onClick={() => {
          if (!volume) changeVolume(100);
          else player.current!.muted = !muted;
        }}
      >
        {muted || !volume ? <VolumeX size={20} aria-hidden /> : <Volume2 size={20} aria-hidden />}
      </button>
      {systemVolume ? (
        <span>请用设备调节音量</span>
      ) : (
        <ValueSlider
          min={0}
          max={100}
          value={muted ? 0 : volume}
          label="音量"
          unit="%"
          readout={false}
          onChange={changeVolume}
        />
      )}
    </>
  );
}
