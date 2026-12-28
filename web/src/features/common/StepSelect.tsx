import { Button, Group, Select } from "@mantine/core";
import { ChevronLeft, ChevronRight } from "lucide-react";

interface StepSelectProps {
  label: string;
  previousLabel: string;
  nextLabel: string;
  options: string[];
  index: number;
  onChange: (index: number) => void;
}

export function StepSelect({
  label,
  previousLabel,
  nextLabel,
  options,
  index,
  onChange,
}: StepSelectProps) {
  return (
    <Group gap={6} wrap="nowrap" maw="100%">
      <Button
        variant="default"
        w={44}
        px={0}
        aria-label={previousLabel}
        disabled={index <= 0}
        onClick={() => onChange(index - 1)}
      >
        <ChevronLeft size={18} aria-hidden />
      </Button>
      <Select
        aria-label={label}
        w={180}
        value={String(index)}
        data={options.map((text, i) => ({ value: String(i), label: text }))}
        onChange={(value) => {
          if (value !== null) onChange(Number(value));
        }}
      />
      <Button
        variant="default"
        w={44}
        px={0}
        aria-label={nextLabel}
        disabled={index >= options.length - 1}
        onClick={() => onChange(index + 1)}
      >
        <ChevronRight size={18} aria-hidden />
      </Button>
    </Group>
  );
}
