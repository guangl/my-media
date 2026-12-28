import { Checkbox, Radio } from "@mantine/core";
import { useId } from "react";
import type { ReactNode } from "react";
import "./optionGroup.css";

type Options<T extends string, Value> = {
  label: string;
  options: readonly { value: T; label: string; disabled?: boolean }[];
  value: Value;
  onChange: (value: Value) => void;
  disabled?: boolean;
  error?: string;
};

function OptionsLayout({
  label,
  error,
  multiple,
  children,
}: {
  label: string;
  error?: string;
  multiple?: boolean;
  children: ReactNode;
}) {
  const message = useId();
  return (
    <div
      className="optionGroup"
      role={multiple ? "group" : "radiogroup"}
      aria-label={label}
      aria-invalid={error ? true : undefined}
      aria-describedby={error ? message : undefined}
    >
      {children}
      {error && (
        <span className="optionError" id={message} role="alert">
          {error}
        </span>
      )}
    </div>
  );
}

export function RadioGroup<T extends string>({
  label,
  options,
  value,
  onChange,
  disabled,
  error,
}: Options<T, T>) {
  const name = useId();
  return (
    <OptionsLayout label={label} error={error}>
      <div className="optionList">
        {options.map((option) => (
          <Radio
            key={option.value}
            name={name}
            value={option.value}
            label={option.label}
            disabled={disabled || option.disabled}
            checked={value === option.value}
            onChange={() => onChange(option.value)}
          />
        ))}
      </div>
    </OptionsLayout>
  );
}

export function CheckboxGroup<T extends string>({
  label,
  options,
  value,
  onChange,
  disabled,
  error,
  selectAll = false,
}: Options<T, T[]> & { selectAll?: boolean }) {
  const selected = new Set(value);
  const available = options.filter((option) => !option.disabled).map((option) => option.value);
  const count = available.filter((key) => selected.has(key)).length;
  function update(keys: T[], checked: boolean) {
    // Hidden and disabled values are outside the scope of "select all".
    const next = new Set(selected);
    for (const key of keys) {
      if (checked) next.add(key);
      else next.delete(key);
    }
    onChange([...next]);
  }
  return (
    <OptionsLayout label={label} error={error} multiple>
      {selectAll && (
        <div className="optionAll">
          <Checkbox
            label="全选"
            checked={count > 0 && count === available.length}
            indeterminate={count > 0 && count < available.length}
            disabled={disabled || !available.length}
            onChange={(event) => update(available, event.currentTarget.checked)}
          />
          <span>
            已选 {count} / {available.length}
          </span>
        </div>
      )}
      <div className="optionList">
        {options.map((option) => (
          <Checkbox
            key={option.value}
            label={option.label}
            value={option.value}
            disabled={disabled || option.disabled}
            checked={selected.has(option.value)}
            onChange={(event) => update([option.value], event.currentTarget.checked)}
          />
        ))}
      </div>
    </OptionsLayout>
  );
}
