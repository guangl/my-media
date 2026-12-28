import { CloseButton, TextInput } from "@mantine/core";
import type { TextInputProps } from "@mantine/core";
import { Search, X } from "lucide-react";
import { useRef } from "react";
import type { KeyboardEvent } from "react";
import "./searchField.css";

type SearchFieldProps = Omit<
  TextInputProps,
  "type" | "label" | "value" | "defaultValue" | "onChange" | "leftSection" | "rightSection"
> &
  ({ label: string } | { "aria-label": string; label?: never }) & {
    value: string;
    onChange: (value: string) => void;
  };

export function SearchField({ value, onChange, className, onKeyDown, ...props }: SearchFieldProps) {
  const input = useRef<HTMLInputElement>(null);
  const clearable = value.length > 0 && !props.disabled && !props.readOnly;

  function clear() {
    onChange("");
    input.current?.focus({ preventScroll: true });
  }

  function handleKey(event: KeyboardEvent<HTMLElement>) {
    if (event.key !== "Escape" && event.key !== "Enter") return;
    // Leave candidate selection and cancellation to the IME, including Safari's final key.
    if (event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229) {
      event.stopPropagation();
      return;
    }
    if (event.key === "Escape" && clearable) {
      event.preventDefault();
      event.stopPropagation();
      clear();
    }
  }

  return (
    <TextInput
      enterKeyHint="search"
      {...props}
      ref={input}
      className={className ? `searchField ${className}` : "searchField"}
      value={value}
      onChange={(event) => onChange(event.currentTarget.value)}
      onKeyDown={(event) => {
        handleKey(event);
        if (!event.isPropagationStopped()) onKeyDown?.(event);
      }}
      data-mantine-stop-propagation={clearable || undefined}
      leftSection={<Search size={17} aria-hidden />}
      leftSectionPointerEvents="none"
      rightSectionWidth={44}
      rightSectionPointerEvents="all"
      rightSection={
        clearable && (
          <CloseButton
            type="button"
            aria-label="清空搜索内容"
            aria-description={props["aria-label"] ?? props.label}
            data-mantine-stop-propagation
            className="searchFieldClear"
            size="xl"
            variant="transparent"
            icon={<X size={20} aria-hidden />}
            onMouseDown={(event) => event.preventDefault()}
            onClick={clear}
            onKeyDown={handleKey}
          />
        )
      }
    />
  );
}
