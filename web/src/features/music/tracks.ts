import type { ContentUnit } from "../../gen/mymedia/v1/system_pb";

type Cue = Pick<ContentUnit, "startMs">;

export function trackStart(unit: Cue) {
  return Number(unit.startMs) / 1000;
}

export function trackBounds(units: Cue[], index: number, duration: number) {
  const start = trackStart(units[index]);
  const end = units[index + 1] ? trackStart(units[index + 1]) : duration;
  return { start, end, length: Math.max(0, end - start) };
}

// The audio runs continuously between CUE markers. A seek can skip many markers.
export function trackAt(units: Cue[], seconds: number) {
  let lo = 0;
  let hi = units.length;
  while (lo + 1 < hi) {
    const mid = Math.floor((lo + hi) / 2);
    if (trackStart(units[mid]) <= seconds) lo = mid;
    else hi = mid;
  }
  return lo;
}

export function audioPosition(units: Cue[], seconds: number, measuredSeconds: number) {
  const elapsed = Math.floor(seconds * 1000 + 1e-6);
  const limit = Math.round(measuredSeconds * 1000);
  const positionMs = limit > 0 ? Math.min(elapsed, limit) : elapsed;
  return { index: trackAt(units, positionMs / 1000), positionMs };
}

export function cueTime(seconds: number) {
  if (!Number.isFinite(seconds) || seconds < 0) return "–:––";
  const whole = Math.floor(seconds);
  const minutes = Math.floor(whole / 60);
  const pair = (value: number) => String(value).padStart(2, "0");
  const prefix = minutes >= 60 ? Math.floor(minutes / 60) + ":" + pair(minutes % 60) : minutes;
  return prefix + ":" + pair(whole % 60);
}

export function resumeTime(saved: string | null, start: number, end: number) {
  const seconds = Number(saved);
  return Number.isFinite(seconds) && seconds >= start && seconds < end ? seconds : start;
}

// Manual skips cross file boundaries when a queue is available. Only local
// lists with multiple tracks wrap their controls in repeat-all mode.
export function trackStep(target: number, count: number, wrap: boolean, changeFile?: () => void) {
  if (target >= 0 && target < count) return { index: target };
  if (changeFile) return { changeFile };
  if (wrap && count > 1) return { index: target < 0 ? count - 1 : 0 };
  return undefined;
}
