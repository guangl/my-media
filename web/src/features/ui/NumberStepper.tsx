import { TextInput, VisuallyHidden } from "@mantine/core";
import type { TextInputProps } from "@mantine/core";
import { useMergedRef, useUncontrolled } from "@mantine/hooks";
import { Minus, Plus } from "lucide-react";
import { useRef } from "react";
import type { Ref } from "react";
import { numberScale } from "./numberScale";
import "./numberStepper.css";

type NumberStepperProps = Omit<
  TextInputProps,
  | "type"
  | "label"
  | "min"
  | "max"
  | "step"
  | "value"
  | "defaultValue"
  | "onChange"
  | "leftSection"
  | "rightSection"
> & {
  ref?: Ref<HTMLInputElement>;
  label: string;
  hideLabel?: boolean;
  min: number;
  max?: number;
  step?: number;
} & (
    | { value: string; onChange: (value: string) => void; defaultValue?: never }
    | { defaultValue?: number | string; value?: never; onChange?: (value: string) => void }
  );

export function NumberStepper({
  label,
  hideLabel,
  min,
  max,
  step = 1,
  value,
  defaultValue,
  onChange,
  className,
  ref,
  ...props
}: NumberStepperProps) {
  const input = useRef<HTMLInputElement>(null);
  const fieldRef = useMergedRef(input, ref);
  const [draft, change] = useUncontrolled({
    value,
    defaultValue: defaultValue === undefined ? undefined : String(defaultValue),
    finalValue: "",
    onChange,
  });
  const { increment, last } = numberScale(min, max ?? min, step);
  const current = draft === "" ? undefined : Number(draft);
  const locked = props.disabled || props.readOnly;

  function adjust(direction: "stepDown" | "stepUp") {
    const field = input.current;
    if (!field) return;
    // Match the native arrow keys, including fractional steps and off-grid edits.
    if (field.value === "") return change(String(min));
    field[direction]();
    change(field.value);
  }

  return (
    <TextInput
      {...props}
      className={className ? `numberStepper ${className}` : "numberStepper"}
      ref={fieldRef}
      type="number"
      inputMode={
        Number.isInteger(increment) && Number.isInteger(min) && min >= 0 ? "numeric" : "decimal"
      }
      label={hideLabel ? undefined : label}
      aria-label={hideLabel ? label : props["aria-label"]}
      min={min}
      max={max}
      step={increment}
      value={draft}
      onChange={(event) => change(event.currentTarget.value)}
      leftSectionWidth="var(--control-height)"
      leftSectionPointerEvents="all"
      leftSection={
        <button
          type="button"
          disabled={locked || (current !== undefined && current <= min)}
          onMouseDown={(event) => event.preventDefault()}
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
          disabled={locked || (max !== undefined && current !== undefined && current >= last)}
          onMouseDown={(event) => event.preventDefault()}
          onClick={() => adjust("stepUp")}
        >
          <Plus size={17} aria-hidden />
          <VisuallyHidden>增加{label}</VisuallyHidden>
        </button>
      }
    />
  );
}
