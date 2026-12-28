import {
  ActionIcon,
  Button,
  Checkbox,
  createTheme,
  Progress,
  Radio,
  Select,
  Switch,
} from "@mantine/core";
import { Check, ChevronDown } from "lucide-react";

export const theme = createTheme({
  primaryColor: "blue",
  defaultRadius: "md",
  fontFamily: "inherit",
  components: {
    Button: Button.extend({
      defaultProps: { variant: "filled" },
      vars: (_, { color, variant }) => {
        const danger = color === "red";
        const tone = danger ? "var(--danger)" : "var(--accent)";
        if (variant === "filled") {
          return {
            root: {
              "--button-color": danger ? "var(--on-danger)" : "var(--on-accent)",
              "--button-bg": danger ? "var(--danger-fill)" : tone,
              "--button-hover": danger ? "var(--danger-hover)" : "var(--accent-hover)",
            },
          };
        }
        if (variant === "light" || variant === "subtle") {
          return {
            root: {
              "--button-color": tone,
              "--button-bg":
                variant === "light"
                  ? `color-mix(in srgb, ${tone} 12%, transparent)`
                  : "transparent",
              "--button-hover": `color-mix(in srgb, ${tone} 18%, transparent)`,
            },
          };
        }
        return { root: {} };
      },
    }),
    ActionIcon: ActionIcon.extend({
      defaultProps: { color: "var(--accent)", variant: "subtle" },
    }),
    Progress: Progress.extend({
      defaultProps: { color: "var(--accent)" },
    }),
    Checkbox: Checkbox.extend({
      defaultProps: { color: "var(--accent)", iconColor: "var(--on-accent)", radius: "6px" },
    }),
    Radio: Radio.extend({
      defaultProps: { color: "var(--accent)", iconColor: "var(--on-accent)", radius: "100%" },
    }),
    Switch: Switch.extend({
      defaultProps: { color: "var(--accent)", size: "md", withThumbIndicator: false },
    }),
    Select: Select.extend({
      defaultProps: {
        allowDeselect: false,
        rightSection: <ChevronDown size={16} aria-hidden />,
        rightSectionPointerEvents: "none",
        maxDropdownHeight: 300,
        comboboxProps: { offset: 6, shadow: "lg", zIndex: 400 },
        renderOption: ({ option, checked }) => (
          <span className="choice" data-value={option.value}>
            {option.label}
            {checked && <Check size={16} aria-hidden />}
          </span>
        ),
      },
    }),
  },
});
