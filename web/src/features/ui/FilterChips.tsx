import { Check } from "lucide-react";
import "./filterChips.css";

type FilterChipsProps<T extends string> = {
  label: string;
  options: readonly { value: T; label: string; disabled?: boolean }[];
  disabled?: boolean;
} & (
  | { multiple?: false; value: T; onChange: (value: T) => void }
  | { multiple: true; value: readonly T[]; onChange: (value: T[]) => void }
);

export function FilterChips<T extends string>(props: FilterChipsProps<T>) {
  const { label, options, disabled } = props;
  function pick(key: T) {
    if (!props.multiple) {
      if (key !== props.value) props.onChange(key);
      return;
    }
    const values = props.value;
    props.onChange(values.includes(key) ? values.filter((v) => v !== key) : [...values, key]);
  }

  return (
    <div className="filterChips" role="group" aria-label={label}>
      {options.map((option) => {
        const active = props.multiple
          ? props.value.includes(option.value)
          : props.value === option.value;
        return (
          <button
            key={option.value}
            type="button"
            aria-pressed={active}
            disabled={disabled || option.disabled}
            onClick={() => pick(option.value)}
          >
            {active && <Check size={14} aria-hidden />}
            <span>{option.label}</span>
          </button>
        );
      })}
    </div>
  );
}
