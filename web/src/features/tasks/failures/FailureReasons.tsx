import { Button } from "@mantine/core";
import { useState } from "react";
import { FilterChips } from "../../ui/FilterChips";
import type { failureSummary } from "./model";

type Props = {
  summary: ReturnType<typeof failureSummary>;
  disabled: boolean;
  onChange: (reason: string) => void;
};

export function FailureReasons({ summary, disabled, onChange }: Props) {
  const [expanded, setExpanded] = useState(false);
  const { count, reason, options } = summary;
  if (!options.length) return null;
  const compact = options.filter((item, index) => index < 3 || item.value === reason);
  return (
    <div className="queueFailures">
      <div>
        <strong>失败原因</strong>
        <span role="status">仅统计已加载的 {count} 项失败任务</span>
        {options.length > compact.length && (
          <Button
            size="xs"
            variant="subtle"
            aria-expanded={expanded}
            onClick={() => setExpanded(!expanded)}
          >
            {expanded ? "收起原因" : "全部原因 (" + options.length + ")"}
          </Button>
        )}
      </div>
      <FilterChips
        label="按失败原因筛选"
        value={reason}
        options={[{ value: "", label: "全部任务" }, ...(expanded ? options : compact)]}
        disabled={disabled}
        onChange={onChange}
      />
    </div>
  );
}
