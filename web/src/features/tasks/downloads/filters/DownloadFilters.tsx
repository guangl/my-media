import { Button, Group, Select, TextInput } from "@mantine/core";
import { useState } from "react";
import { Notice } from "../../../ui/Notice";
import { RotateCcw, SlidersHorizontal } from "lucide-react";
import { FilterChips } from "../../../ui/FilterChips";
import { SearchField } from "../../../ui/SearchField";
import { downloadOrders } from "../model";
import type { DownloadGroup, DownloadOrder, DownloadType } from "../model";
import { defaults } from "./model";
import type { Filters, downloadView } from "./model";

export function DownloadFilters({
  filters,
  view,
  change,
}: {
  filters: Filters;
  view: ReturnType<typeof downloadView>;
  change: (patch: Partial<Filters>) => void;
}) {
  const [expanded, setExpanded] = useState(false);
  const { group, status, search, type, source, downloader, reason, order, from, until } = filters;
  const summary = [
    source,
    downloader && "下载器 · " + downloader,
    from && "自 " + from,
    until && "至 " + until,
  ]
    .filter(Boolean)
    .join(" · ");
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
        <Group gap="xs">
          <Button
            variant={expanded || from || until ? "light" : "default"}
            size="sm"
            aria-label="更多筛选"
            leftSection={<SlidersHorizontal size={16} aria-hidden />}
            aria-expanded={expanded}
            aria-controls="downloadOptions"
            onClick={() => setExpanded(!expanded)}
          >
            更多筛选
          </Button>
          {(group !== "全部" ||
            status ||
            search ||
            type !== "all" ||
            summary ||
            reason ||
            order !== "default") && (
            <Button
              variant="subtle"
              size="sm"
              px="xs"
              leftSection={<RotateCcw size={15} aria-hidden />}
              onClick={() => change(defaults)}
            >
              清除筛选
            </Button>
          )}
        </Group>
      </div>
      <div className="downloadFilters">
        <Select
          aria-label="具体状态"
          value={status}
          data={statusOptions}
          onChange={(next) => change({ status: next ?? "", reason: "" })}
        />
        <Select<DownloadType>
          allowDeselect={false}
          aria-label="任务类型"
          value={type}
          data={typeOptions}
          onChange={(next) => change({ type: next ?? "all", status: "", reason: "" })}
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
        <Select<DownloadOrder>
          aria-label="下载排序"
          value={order}
          allowDeselect={false}
          data={downloadOrders}
          onChange={(next) => change({ order: next ?? "default" })}
        />
        <SearchField
          aria-label="搜索下载任务"
          placeholder="搜索作品、状态或原因"
          value={search}
          onChange={(next) => change({ search: next })}
        />
      </div>
      <div id="downloadOptions" hidden={!expanded}>
        <div className="downloadOptions">
          <TextInput
            type="date"
            label="开始日期"
            value={from}
            onChange={(event) => change({ from: event.currentTarget.value })}
          />
          <TextInput
            type="date"
            label="结束日期"
            value={until}
            onChange={(event) => change({ until: event.currentTarget.value })}
          />
        </div>
        <small>
          按本地日期筛选，含首尾两天。升级结果按结束时间，其余任务按提交时间。未记录时间的任务不参与日期筛选。
        </small>
      </div>
      {view.invalidRange && <Notice kind="error">结束日期不能早于开始日期。</Notice>}
      {!expanded && summary && (
        <small className="downloadCriteria" role="status">
          {summary} · 匹配 {view.selected.length} 项
        </small>
      )}
      {!!reasonOptions.length && (
        <div className="downloadReasons">
          <span>失败原因按当次记录统计，后续升级成功仍保留原记录。</span>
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
