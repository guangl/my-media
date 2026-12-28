import { Check } from "lucide-react";
import type { LucideIcon } from "lucide-react";
import { useId } from "react";
import type { ReactNode } from "react";

type ChoiceProps<T extends string> = {
  label: string;
  options: readonly { value: T; label: string; icon?: LucideIcon; disabled?: boolean }[];
  value: T;
  onChange: (value: T) => void;
};

export function ChoiceGroup<T extends string>({
  label,
  options,
  value,
  onChange,
  preview,
}: ChoiceProps<T> & { preview?: (option: T) => ReactNode }) {
  const name = useId();
  return (
    <div role="radiogroup" aria-label={label} className={preview ? "choiceCards" : "choiceBar"}>
      {options.map(({ value: key, label: text, icon: Icon, disabled }) => (
        <label key={key}>
          <input
            type="radio"
            name={name}
            value={key}
            disabled={disabled}
            checked={key === value}
            onChange={() => onChange(key)}
          />
          {preview && (
            <span className="choicePreview" aria-hidden>
              {preview(key)}
            </span>
          )}
          <span className="choiceLabel">
            {preview && (
              <span className="choiceMark" aria-hidden>
                <Check size={12} />
              </span>
            )}
            {Icon && <Icon size={16} aria-hidden />}
            {text}
          </span>
        </label>
      ))}
    </div>
  );
}

// A preset applies an edit. After a manual edit, none of the presets may match.
export function PresetGroup<T extends string>({ label, options, value, onChange }: ChoiceProps<T>) {
  return (
    <div className="choiceBar choicePresets" role="group" aria-label={label}>
      {options.map(({ value: key, label: text, icon: Icon, disabled }) => (
        <button
          className="choiceLabel"
          key={key}
          type="button"
          aria-pressed={value === key}
          disabled={disabled}
          onClick={() => onChange(key)}
        >
          {Icon && <Icon size={16} aria-hidden />}
          {text}
        </button>
      ))}
    </div>
  );
}
