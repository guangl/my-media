import { Button, Checkbox, Group, Stack } from "@mantine/core";
import { Link } from "@tanstack/react-router";
import { ArrowUpRight, Download } from "lucide-react";
import { useMemo, useState } from "react";
import { EmptyState } from "../../ui/EmptyState";
import { FilterChips } from "../../ui/FilterChips";
import { Notice } from "../../ui/Notice";
import { Pager } from "../../ui/Pager";
import { checks, inventoryCsv, qualityBreakdown, stateLabel } from "./report";
import type { InventoryRow } from "./report";
import "./inventory.css";

const pageSize = 10;

function download(rows: InventoryRow[], paths: boolean) {
  const file = new Blob([inventoryCsv(rows, paths)], { type: "text/csv;charset=utf-8" });
  const link = document.createElement("a");
  link.href = URL.createObjectURL(file);
  link.download = "片屿-片库盘点.csv";
  link.click();
  // Give the browser time to start the local download.
  window.setTimeout(() => URL.revokeObjectURL(link.href), 1000);
}

export function InventoryReport({
  library,
  rows,
  blocked,
}: {
  library: string;
  rows: InventoryRow[];
  blocked: boolean;
}) {
  const [check, setCheck] = useState(checks[0]);
  const [quality, setQuality] = useState("");
  const [paths, setPaths] = useState(false);
  const [offset, setOffset] = useState(0);
  const options = useMemo(
    () =>
      checks.map(({ label, matches }) => ({
        value: label,
        label: label + " " + rows.filter(matches).length,
      })),
    [rows],
  );
  const scoped = useMemo(() => rows.filter(check.matches), [rows, check]);
  const breakdown = useMemo(() => qualityBreakdown(scoped), [scoped]);
  const filtered = useMemo(
    () => (quality ? scoped.filter((row) => row.quality === quality) : scoped),
    [scoped, quality],
  );
  const exportCount = useMemo(
    () => filtered.reduce((count, row) => (row.privateTitle ? count : count + 1), 0),
    [filtered],
  );
  const seconds = useMemo(() => filtered.reduce((n, row) => n + row.seconds, 0), [filtered]);
  if (!rows.length) return <EmptyState>没有符合条件的文件。</EmptyState>;
  return (
    <Stack gap="md" className="inventoryReport">
      <FilterChips
        label="盘点项目"
        options={options}
        value={check.label}
        onChange={(value) => {
          setCheck(checks.find((entry) => entry.label === value)!);
          setQuality("");
          setOffset(0);
        }}
      />
      {!scoped.length ? (
        <EmptyState>这个项目下没有文件。</EmptyState>
      ) : (
        <>
          <div className="qualityBars" role="group" aria-label="按分辨率筛选">
            {breakdown.map(({ label, count }) => (
              <button
                type="button"
                key={label}
                aria-pressed={quality === label}
                onClick={() => {
                  setQuality(quality === label ? "" : label);
                  setOffset(0);
                }}
              >
                <strong>{label}</strong>
                <span aria-hidden>
                  <i style={{ width: (count / scoped.length) * 100 + "%" }} />
                </span>
                <span>{count} 个</span>
              </button>
            ))}
          </div>
          {blocked ? (
            <Notice>为保护隐私，含私密目录的媒体库不支持导出。</Notice>
          ) : (
            exportCount < filtered.length && (
              <Notice kind="warning">导出时跳过私密记录，可导出 {exportCount} 个文件。</Notice>
            )
          )}
          <Group justify="space-between" gap="xs">
            <strong aria-live="polite">
              {filtered.length} 个文件 ·{" "}
              {seconds ? "已知时长 " + (seconds / 3600).toFixed(1) + " 小时" : "时长未知"}
            </strong>
            {!blocked && exportCount > 0 && (
              <Group gap="sm">
                <Checkbox
                  label="包含文件路径"
                  checked={paths}
                  onChange={(e) => setPaths(e.currentTarget.checked)}
                />
                <Button
                  variant="light"
                  leftSection={<Download aria-hidden size={16} />}
                  onClick={() => download(filtered, paths)}
                >
                  导出 CSV
                </Button>
              </Group>
            )}
          </Group>
          <ul className="inventoryRows">
            {filtered.slice(offset, offset + pageSize).map((row) => (
              <li key={row.id}>
                <div>
                  <Link
                    to="/catalog"
                    search={{ library, files: "1", item: row.id }}
                    target="_blank"
                    rel="noopener"
                    title="在新标签页查看文件详情"
                  >
                    {row.title || "未命名"}
                    {row.episode &&
                      " · S" +
                        (row.season || "1").padStart(2, "0") +
                        " E" +
                        row.episode.padStart(2, "0")}
                    <ArrowUpRight size={15} aria-hidden />
                  </Link>
                  <small>{row.path}</small>
                </div>
                <div>
                  <span>{[row.quality, row.video, row.range].filter(Boolean).join(" · ")}</span>
                  <small>
                    {stateLabel(row)} · {row.caption}
                  </small>
                </div>
              </li>
            ))}
          </ul>
          {filtered.length > pageSize && (
            <Pager
              label="盘点结果分页"
              total={filtered.length}
              offset={offset}
              pageSize={pageSize}
              onChange={setOffset}
            />
          )}
        </>
      )}
    </Stack>
  );
}
