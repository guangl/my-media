import { Button, Group, Select } from "@mantine/core";
import { RotateCcw } from "lucide-react";
import { FilterChips } from "../../../ui/FilterChips";
import { SearchField } from "../../../ui/SearchField";
import type { DownloadGroup } from "../model";
import { defaults } from "./filters";
import type { Filters, filterDownloads } from "./filters";

export function DownloadFilters({
  filters,
  view,
  change,
}: {
  filters: Filters;
  view: ReturnType<typeof filterDownloads>;
  change: (patch: Partial<Filters>) => void;
}) {
  const { group, status, search, type, source, downloader, reason } = filters;
  const {
    groupOptions,
    statusOptions,
    typeOptions,
    sourceOptions,
    downloaderOptions,
    reasonOptions,
  } = view;
  function selectGroup(next: DownloadGroup) {
    change({ group: next, status: "", reason: "" });
  }

  return (
    <>
      <div className="downloadScope">
        <div className="downloadStates" role="group" aria-label="任务分组">
          {groupOptions.map(({ value, count, label }) => (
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
          data={groupOptions}
          allowDeselect={false}
          onChange={(next) => next && selectGroup(next)}
        />
        {(group !== "全部" || status || search || type || source || downloader) && (
          <Group gap="xs">
            <span role="status">匹配 {view.results.length} 项</span>
            <Button
              variant="subtle"
              size="sm"
              px="xs"
              leftSection={<RotateCcw size={15} aria-hidden />}
              onClick={() => change(defaults)}
            >
              清除筛选
            </Button>
          </Group>
        )}
      </div>
      <div className="downloadFilters">
        <Select
          aria-label="具体状态"
          value={status}
          data={statusOptions}
          onChange={(next) => change({ status: next ?? "", reason: "" })}
        />
        <Select
          aria-label="任务类型"
          value={type}
          data={typeOptions}
          onChange={(next) => change({ type: next ?? "" })}
        />
        <Select
          aria-label="任务来源"
          value={source}
          data={sourceOptions}
          onChange={(next) => change({ source: next ?? "" })}
        />
        <Select
          aria-label="下载器"
          value={downloader}
          data={downloaderOptions}
          onChange={(next) => change({ downloader: next ?? "" })}
        />
        <SearchField
          aria-label="搜索下载任务"
          placeholder="搜索作品、状态或原因"
          value={search}
          onChange={(next) => change({ search: next })}
        />
      </div>
      {!!reasonOptions.length && (
        <div className="downloadReasons">
          <span>按当次失败记录统计，后续升级成功仍保留原记录。</span>
          <Select
            className="downloadReasonPicker"
            aria-label="失败原因"
            value={reason}
            data={reasonOptions}
            onChange={(next) => change({ reason: next ?? "" })}
          />
          <FilterChips
            label="失败原因"
            value={reason}
            options={reasonOptions}
            onChange={(next) => change({ reason: next })}
          />
        </div>
      )}
    </>
  );
}
