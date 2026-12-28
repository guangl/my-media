import { Button } from "@mantine/core";
import { ChevronLeft, ChevronRight } from "lucide-react";
import type { ReactNode } from "react";
import "./pager.css";

type PagerProps = {
  label: string;
  offset: number;
  pageSize: number;
  total: number;
  onChange: (offset: number) => void;
  disabled?: boolean;
  previousLabel?: string;
  nextLabel?: string;
  hasNext?: boolean;
  children?: ReactNode;
};

export function Pager({
  label,
  offset,
  pageSize,
  total,
  onChange,
  disabled,
  previousLabel = "上一页",
  nextLabel = "下一页",
  hasNext = offset + pageSize < total,
  children,
}: PagerProps) {
  return (
    <div role="group" className="mediaPager" aria-label={label}>
      <Button
        type="button"
        variant="default"
        leftSection={<ChevronLeft size={16} aria-hidden />}
        disabled={disabled || offset <= 0}
        onClick={() => onChange(Math.max(0, offset - pageSize))}
      >
        {previousLabel}
      </Button>
      <span aria-live="polite" aria-atomic="true">
        {children ??
          (total > 0 ? `${offset + 1}–${Math.min(offset + pageSize, total)} / ${total}` : "0 / 0")}
      </span>
      <Button
        type="button"
        variant="default"
        rightSection={<ChevronRight size={16} aria-hidden />}
        disabled={disabled || !hasNext}
        onClick={() => onChange(offset + pageSize)}
      >
        {nextLabel}
      </Button>
    </div>
  );
}
