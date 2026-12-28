import { useId } from "react";
import type { CSSProperties, ReactNode } from "react";
import { numberScale } from "./numberScale";
import "./valueSlider.css";

type ValueSliderProps = {
  label: string;
  min: number;
  max: number;
  step?: number;
  unit?: string;
  readout?: ReactNode;
  value: number;
  onChange: (value: number) => void;
  disabled?: boolean;
};

export function ValueSlider({
  label,
  min,
  max,
  step = 1,
  unit,
  readout,
  value,
  onChange,
  disabled,
}: ValueSliderProps) {
  const id = useId();
  const { increment, last, precision, snap } = numberScale(min, max, step);
  const current = snap(value);
  // Use the last reachable tick for both the native thumb and the painted track.
  const progress = last > min ? ((current - min) / (last - min)) * 100 : 0;
  // Reserve the widest reading so dragging across 9 → 10 does not resize the track.
  const whole = Math.max(String(min).split(".")[0].length, String(max).split(".")[0].length);
  const digits = whole + (precision ? precision + 1 : 0);
  return (
    <div className="valueSlider" style={{ "--slider-fill": `${progress}%` } as CSSProperties}>
      <input
        id={id}
        type="range"
        aria-label={label}
        aria-valuetext={unit ? `${current} ${unit}` : undefined}
        min={min}
        max={last}
        step={increment}
        value={current}
        disabled={disabled || min >= last}
        onChange={(event) => onChange(event.currentTarget.valueAsNumber)}
      />
      {readout ?? (
        <output htmlFor={id} dir="ltr" aria-hidden>
          <span style={{ minWidth: `${digits}ch` }}>{current}</span>
          {unit && ` ${unit}`}
        </output>
      )}
    </div>
  );
}
