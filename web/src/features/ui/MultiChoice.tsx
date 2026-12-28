import { MultiSelect, Pill } from "@mantine/core";
import type { ComboboxItem } from "@mantine/core";
import { Check, ChevronDown } from "lucide-react";
import { useRef } from "react";
import "./multiChoice.css";

type MultiChoiceProps = {
  label: string;
  options: readonly ComboboxItem[];
  value: string[];
  onChange: (values: string[]) => void;
  placeholder?: string;
  disabled?: boolean;
  error?: string | boolean;
};

export function MultiChoice({
  label,
  options,
  value,
  onChange,
  placeholder,
  disabled,
  error,
}: MultiChoiceProps) {
  const input = useRef<HTMLInputElement>(null);
  // Clear only editable selections, just as removing a single tag would.
  const locked = value.filter((id) => options.some((item) => item.value === id && item.disabled));
  return (
    <MultiSelect
      ref={input}
      aria-label={label}
      aria-autocomplete="list"
      attributes={{ options: { "aria-multiselectable": true } }}
      data={options}
      value={value}
      onChange={(values) => onChange(values.length ? values : locked)}
      placeholder={value.length ? undefined : placeholder}
      disabled={disabled}
      error={error}
      searchable
      clearable={value.length > locked.length}
      clearButtonProps={{
        "aria-label": `清空${label}`,
        "aria-hidden": false,
        tabIndex: 0,
        onClick: () => input.current?.focus(),
      }}
      rightSection={<ChevronDown size={16} aria-hidden />}
      comboboxProps={{ offset: 6, shadow: "lg", zIndex: 400 }}
      maxDropdownHeight={300}
      nothingFoundMessage={<span role="status">没有匹配的选项</span>}
      renderOption={({ option, checked }) => (
        <>
          <span className="multiChoiceMark" aria-hidden>
            {checked && <Check size={14} strokeWidth={3} />}
          </span>
          {option.label}
        </>
      )}
      renderPill={({ option, value: id, onRemove }) => (
        <Pill
          title={option?.label ?? id}
          disabled={disabled || option?.disabled}
          withRemoveButton={!disabled && !option?.disabled}
          removeButtonProps={{
            "aria-label": `移除${option?.label ?? id}`,
            "aria-hidden": false,
            tabIndex: 0,
          }}
          onRemove={() => {
            onRemove?.();
            input.current?.focus();
          }}
        >
          {option?.label ?? id}
        </Pill>
      )}
    />
  );
}
