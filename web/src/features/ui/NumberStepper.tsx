import { TextInput, VisuallyHidden } from "@mantine/core";
import { Minus, Plus } from "lucide-react";
import { useRef } from "react";
import { numberScale } from "./numberScale";
import "./numberStepper.css";

type NumberStepperProps = {
  label: string;
  hideLabel?: boolean;
  min: number;
  max: number;
  step?: number;
  value: string;
  onChange: (value: string) => void;
  disabled?: boolean;
  error?: string | boolean;
};

export function NumberStepper({
  label,
  hideLabel,
  min,
  max,
  step = 1,
  value,
  onChange,
  disabled,
  error,
}: NumberStepperProps) {
  const input = useRef<HTMLInputElement>(null);
  const { increment, last } = numberScale(min, max, step);
  const current = value === "" ? undefined : Number(value);

  function adjust(direction: "stepDown" | "stepUp") {
    const field = input.current;
    if (!field) return;
    // Match the native arrow keys, including fractional steps and off-grid edits.
    if (field.value === "") return onChange(String(min));
    field[direction]();
    onChange(field.value);
  }

  return (
    <TextInput
      className="numberStepper"
      ref={input}
      type="number"
      inputMode={
        Number.isInteger(increment) && Number.isInteger(min) && min >= 0 ? "numeric" : "decimal"
      }
      label={hideLabel ? undefined : label}
      aria-label={hideLabel ? label : undefined}
      min={min}
      max={max}
      step={increment}
      value={value}
      onChange={(event) => onChange(event.currentTarget.value)}
      disabled={disabled}
      error={error}
      leftSectionWidth="var(--control-height)"
      leftSectionPointerEvents="all"
      leftSection={
        <button
          type="button"
          disabled={disabled || (current !== undefined && current <= min)}
          onClick={() => adjust("stepDown")}
        >
          <Minus size={17} aria-hidden />
          <VisuallyHidden>减少{label}</VisuallyHidden>
        </button>
      }
      rightSectionWidth="var(--control-height)"
      rightSectionPointerEvents="all"
      rightSection={
        <button
          type="button"
          disabled={disabled || (current !== undefined && current >= last)}
          onClick={() => adjust("stepUp")}
        >
          <Plus size={17} aria-hidden />
          <VisuallyHidden>增加{label}</VisuallyHidden>
        </button>
      }
    />
  );
}
