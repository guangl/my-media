import { Group, Select, SimpleGrid, Stack, Switch } from "@mantine/core";
import { Columns2 } from "lucide-react";
import { useState } from "react";
import { Notice } from "../ui/Notice";
import { VersionConditions, useVersions } from "./VersionConditions";
import { comparisonRows, versionPair } from "./comparison";
import type { Ref } from "./comparison";
import "./comparison.css";

export function VersionComparison({ library, item }: { library: string; item: Ref }) {
  const [open, setOpen] = useState(false);
  const [selected, setSelected] = useState<[string, string]>();
  const [onlyChanges, setOnlyChanges] = useState(false);
  const { query, conditions, setConditions } = useVersions(library, item, open);
  const report = query.data;
  const [a, b] = report ? versionPair(report, item.id, selected) : [];
  const rows = report && a && b ? comparisonRows(report, a, b) : [];
  const changes = rows.filter((row) => row.different);
  const options = report?.versions.map(({ id, path }) => ({ value: id, label: path })) ?? [];
  return (
    <details className="versionComparison" onToggle={(event) => setOpen(event.currentTarget.open)}>
      <summary>
        <Columns2 size={17} aria-hidden />
        同一剪辑版本对比
      </summary>
      {open && (
        <Stack gap="sm">
          {(!report || b) && (
            <VersionConditions
              conditions={conditions}
              onChange={(next) => {
                if (a && b) setSelected([a.id, b.id]);
                setConditions(next);
              }}
            />
          )}
          {query.isError ? (
            <Notice kind="error" action={{ label: "重试", onClick: () => void query.refetch() }}>
              无法读取版本
            </Notice>
          ) : !report ? (
            <Notice>正在读取版本…</Notice>
          ) : !a || !b ? (
            <Notice>同一剪辑下暂无其他版本。</Notice>
          ) : (
            <>
              {options.length > 2 && (
                <SimpleGrid type="container" cols={{ base: 1, "26rem": 2 }} spacing="sm">
                  <Select
                    label="版本 A"
                    value={a.id}
                    data={options.filter((o) => o.value !== b.id)}
                    onChange={(next) => next && setSelected([next, b.id])}
                  />
                  <Select
                    label="版本 B"
                    value={b.id}
                    data={options.filter((o) => o.value !== a.id)}
                    onChange={(next) => next && setSelected([a.id, next])}
                  />
                </SimpleGrid>
              )}
              <Group justify="space-between" gap="xs">
                <span role="status">
                  {options.length} 个版本 · {changes.length} 项差异
                </span>
                <Switch
                  label="只看差异"
                  checked={onlyChanges}
                  onChange={(event) => setOnlyChanges(event.currentTarget.checked)}
                />
              </Group>
              <table aria-label="版本参数对比">
                <thead>
                  <tr>
                    <th scope="col">文件</th>
                    <th scope="col">
                      版本 A<span>{a.path}</span>
                    </th>
                    <th scope="col">
                      版本 B<span>{b.path}</span>
                    </th>
                  </tr>
                </thead>
                <tbody>
                  {(onlyChanges ? changes : rows).map((row) => (
                    <tr key={row.label} data-changed={row.different || undefined}>
                      <th scope="row">{row.label}</th>
                      <td>{row.left}</td>
                      <td>{row.right}</td>
                    </tr>
                  ))}
                  {onlyChanges && !changes.length && (
                    <tr>
                      <td colSpan={3}>已知参数没有差异。</td>
                    </tr>
                  )}
                </tbody>
              </table>
              <p>只读对比，不会更改设备首选。未知参数不计入差异。</p>
              {!report.recommended && <Notice>没有符合当前条件的版本。</Notice>}
            </>
          )}
        </Stack>
      )}
    </details>
  );
}
