import { Button, Group, Select, TextInput } from "@mantine/core";
import { SlidersHorizontal } from "lucide-react";
import { useState } from "react";
import { Notice } from "../../../ui/Notice";
import { SearchField } from "../../../ui/SearchField";
import type { Download, DownloadGroup } from "../model";
import { defaults, filterChoices, orders } from "./model";
import type { downloadView, Filters } from "./model";

export function DownloadFilters({
  rows,
  filters,
  view,
  onChange,
}: {
  rows: Download[];
  filters: Filters;
  view: ReturnType<typeof downloadView>;
  onChange: (next: Filters) => void;
}) {
  const [expanded, setExpanded] = useState(false);
  const { group, status, search, source, downloader, from, until, order } = filters;
  const summary = [
    source,
    downloader && "下载器 · " + downloader,
    from && "自 " + from,
    until && "至 " + until,
    order !== defaults.order && order,
  ]
    .filter(Boolean)
    .join(" · ");
  const active = summary || group !== defaults.group || status || search;
  const options = expanded && filterChoices(rows, filters);
  function selectGroup(next: DownloadGroup) {
    onChange({ ...filters, group: next, status: "" });
  }
  return (
    <div>
      <div className="downloadFilters">
        <div className="downloadStates" role="group" aria-label="任务分组">
          {view.groupOptions.map(({ value, count, label }) => (
            <button
              type="button"
              key={value}
              aria-label={label}
              aria-pressed={group === value}
              onClick={() => selectGroup(value)}
            >
              {value} <span>{count}</span>
            </button>
          ))}
        </div>
        <Select<DownloadGroup>
          className="downloadGroupPicker"
          aria-label="任务分组"
          value={group}
          data={view.groupOptions}
          onChange={(next) => next && selectGroup(next)}
        />
        <Select
          className="downloadStatePicker"
          aria-label="具体状态"
          value={status}
          data={view.statusOptions}
          onChange={(next) => onChange({ ...filters, status: next ?? "" })}
        />
        <div className="downloadSearch">
          <SearchField
            aria-label="搜索下载任务"
            placeholder="搜索作品、状态或原因"
            value={search}
            onChange={(next) => onChange({ ...filters, search: next })}
          />
          <Button
            variant={expanded || summary ? "light" : "default"}
            size="sm"
            aria-label="更多筛选"
            leftSection={<SlidersHorizontal size={16} aria-hidden />}
            aria-expanded={expanded}
            aria-controls="downloadOptions"
            onClick={() => setExpanded(!expanded)}
          >
            <span>更多筛选</span>
          </Button>
        </div>
      </div>
      <div id="downloadOptions" hidden={!expanded}>
        {options && (
          <>
            <div className="downloadOptions">
              <Select
                label="任务来源"
                value={source}
                data={options.sources}
                onChange={(next) => onChange({ ...filters, source: next ?? "" })}
              />
              <Select
                label="下载器"
                value={downloader}
                data={options.downloaders}
                onChange={(next) => onChange({ ...filters, downloader: next ?? "" })}
              />
              <TextInput
                type="date"
                label="开始日期"
                value={from}
                onChange={(event) => onChange({ ...filters, from: event.currentTarget.value })}
              />
              <TextInput
                type="date"
                label="结束日期"
                value={until}
                onChange={(event) => onChange({ ...filters, until: event.currentTarget.value })}
              />
              <Select<Filters["order"]>
                label="排序方式"
                value={order}
                data={[...orders]}
                allowDeselect={false}
                onChange={(next) => next && onChange({ ...filters, order: next })}
              />
            </div>
            <small>
              按本地日期筛选，含首尾两天。升级结果按结束时间，其余任务按提交时间。未记录时间的任务不参与日期筛选。
            </small>
          </>
        )}
      </div>
      {view.invalidRange && <Notice kind="error">结束日期不能早于开始日期。</Notice>}
      {active && (
        <Group className="downloadSummary" gap="xs" justify="space-between" mt="xs">
          <small role="status">
            {!expanded && summary && summary + " · "}共 {view.selected.length} 项
          </small>
          <Button variant="subtle" size="xs" onClick={() => onChange(defaults)}>
            清空筛选
          </Button>
        </Group>
      )}
    </div>
  );
}
