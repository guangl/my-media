import { Button, Group, Select } from "@mantine/core";
import { Download } from "lucide-react";
import { useState } from "react";
import { downloadCsv } from "../common/csv";
import { SearchField } from "../ui/SearchField";
import { findingLocation, issueRows, reviewChecks } from "./deepChecks";
import type { DeepCheck, ReviewRow } from "./deepChecks";

export function DeepCheckResults({ checks }: { checks: DeepCheck[] }) {
  const [filter, setFilter] = useState("all");
  const [path, setPath] = useState("");
  const { rows, issues, kinds } = reviewChecks(checks, filter, path);
  if (!checks.length && filter === "all" && !path) return <p>暂无深检记录。</p>;
  return (
    <>
      <Group gap="sm" mt="lg">
        <Select
          label="深检结果"
          flex="1 1 160px"
          value={filter}
          allowDeselect={false}
          onChange={(next) => setFilter(next ?? "all")}
          data={[
            { value: "all", label: "全部记录" },
            { value: "review", label: "全部待排查" },
            { value: "failed", label: "未能完成检查" },
            { value: "stale", label: "文件已变化" },
            { value: "findings", label: "有可疑片段" },
            ...kinds.map((kind) => ({ value: "kind:" + kind, label: "可疑片段 · " + kind })),
          ]}
        />
        <SearchField label="按文件路径搜索" flex="2 1 180px" value={path} onChange={setPath} />
      </Group>
      <Group justify="space-between" gap="xs" my="sm">
        <small aria-live="polite">
          本库近期 {checks.length} 个文件 · 符合筛选 {rows.length} 个 · 待排查 {issues.length} 个
        </small>
        <Button
          type="button"
          variant="default"
          leftSection={<Download size={16} aria-hidden />}
          disabled={!issues.length}
          onClick={() => downloadCsv("片屿-近期深检异常.csv", issueRows(issues))}
        >
          导出异常 CSV
        </Button>
      </Group>
      <small>仅导出筛选中的可疑片段、检查失败和文件已变化的记录，包含完整文件路径。</small>
      {!rows.length && <p>没有符合筛选条件的深检记录。</p>}
      {rows.map((row) => (
        <CheckRow key={row.id} row={row} />
      ))}
    </>
  );
}

function CheckRow({ row }: { row: ReviewRow }) {
  const [expanded, setExpanded] = useState(false);
  const visible = expanded ? row.findings : row.findings.slice(0, 3);
  return (
    <article style={{ marginBlock: 14, overflowWrap: "anywhere" }}>
      <strong className={row.needsReview ? "warn" : undefined}>
        {row.label}
        {row.findings.length > 0 && ` · ${row.findings.length} 个可疑片段`}
      </strong>{" "}
      · 计划时间 {new Date(row.due).toLocaleString()}
      <p>{row.path}</p>
      {visible.map((f, i) => (
        <span key={i}>
          {f.kind} {findingLocation(f)}　
        </span>
      ))}
      {row.findings.length > 3 && (
        <Button
          type="button"
          variant="subtle"
          size="compact-sm"
          aria-expanded={expanded}
          onClick={() => setExpanded(!expanded)}
        >
          {expanded ? "收起片段" : `展开其余 ${row.findings.length - 3} 个片段`}
        </Button>
      )}
      {row.limited && <p>仅保留前 500 个时间点</p>}
    </article>
  );
}
