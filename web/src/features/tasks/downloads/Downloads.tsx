import { Button, Group, Progress, Stack, Text } from "@mantine/core";
import { useMutation, useQuery } from "@tanstack/react-query";
import { RefreshCw } from "lucide-react";
import { useMemo, useState } from "react";
import { subscriptionRequest } from "../../../api/client";
import { subscriptionOptions } from "../../subscriptions/queries";
import { EmptyState } from "../../ui/EmptyState";
import { FilterChips } from "../../ui/FilterChips";
import { Notice } from "../../ui/Notice";
import { Pager } from "../../ui/Pager";
import { SearchField } from "../../ui/SearchField";
import { actions, downloadRows, groups, transferProgress } from "./model";
import type { Download } from "./model";
import "./downloads.css";

const pageSize = 20;
const date = new Intl.DateTimeFormat("zh-CN", {
  month: "numeric",
  day: "numeric",
  hour: "2-digit",
  minute: "2-digit",
});

function DownloadRow({
  row,
  disabled,
  run,
}: {
  row: Download;
  disabled: boolean;
  run: () => void;
}) {
  const { job, title, group, status, detail, action } = row;
  const progress = job && group !== "已结束" ? transferProgress(job) : undefined;
  return (
    <article className="downloadRow" data-group={group} aria-label={title}>
      <div className="downloadInfo">
        <Group gap="xs">
          <span className="downloadState">{status}</span>
          <small>
            {row.type}
            {job?.at ? " · " + date.format(job.at * 1000) + " 提交" : ""}
          </small>
        </Group>
        <strong>{title}</strong>
        {detail && <small>{detail}</small>}
      </div>
      {progress && (
        <div className="downloadProgress">
          <small>{progress.label}</small>
          <Progress value={progress.value} aria-label={title + " 下载进度"} />
        </div>
      )}
      {action && (
        <Button variant="default" size="sm" disabled={disabled} onClick={run}>
          {actions[action]}
        </Button>
      )}
    </article>
  );
}

export function Downloads() {
  const [search, setSearch] = useState("");
  const [filter, setFilter] = useState("全部");
  const [start, setStart] = useState(0);
  const query = useQuery({ ...subscriptionOptions, refetchInterval: 10000 });
  const data = query.data;
  const mutation = useMutation({
    gcTime: 0,
    mutationFn: async ({ action, job, id, title }: Download) => {
      if (!action) return;
      await subscriptionRequest(action, job ? { tag: job.tag } : { key: id });
      return "《" + title + "》已提交“" + actions[action] + "”请求。";
    },
    onSuccess: async () => {
      await query.refetch();
    },
  });
  const rows = useMemo(() => (data ? downloadRows(data) : []), [data]);
  const text = search.trim().toLowerCase();
  const matches = rows.filter((row) => row.title.toLowerCase().includes(text));
  const selected = filter === "全部" ? matches : matches.filter((row) => row.group === filter);
  const offset = Math.min(start, Math.max(0, Math.ceil(selected.length / pageSize) - 1) * pageSize);
  const online = data?.downloader?.connected;
  const live = data?.live && !data.preview;
  return (
    <section className="panel downloadPanel">
      <Stack>
        <div className="queueHeader">
          <Group gap="sm">
            <h2>下载任务</h2>
            {data && (
              <span className="queueStatus" data-waiting={!online}>
                {online ? "下载器在线" : data.downloader ? "下载器离线" : "未配置下载器"}
              </span>
            )}
          </Group>
          <Group gap="sm">
            {data && (
              <Text size="sm" c="dimmed">
                {data.preview
                  ? "仅模拟"
                  : live
                    ? "每 " + data.interval + " 分钟检查订阅"
                    : "调度已暂停"}
              </Text>
            )}
            <Button
              variant="default"
              size="sm"
              leftSection={<RefreshCw size={15} />}
              disabled={query.isFetching}
              onClick={() => void query.refetch()}
            >
              刷新状态
            </Button>
          </Group>
        </div>
        {query.isError ? (
          <Notice kind="error">
            {query.error.message}
            {data && "，当前显示上次读取的状态。"}
          </Notice>
        ) : (
          !data && <Notice>正在读取下载任务…</Notice>
        )}
        {mutation.isError && <Notice kind="error">{mutation.error.message}</Notice>}
        {mutation.data && <Notice kind="success">{mutation.data}</Notice>}
        {data && (
          <>
            <div className="downloadFilters">
              <FilterChips
                label="下载状态"
                value={filter}
                onChange={(next) => {
                  setFilter(next);
                  setStart(0);
                }}
                options={["全部", ...groups].map((value) => ({
                  value,
                  label:
                    value +
                    " " +
                    (value === "全部"
                      ? matches.length
                      : matches.filter((row) => row.group === value).length),
                }))}
              />
              <SearchField
                aria-label="搜索下载任务"
                placeholder="搜索作品名称"
                value={search}
                onChange={(next) => {
                  setSearch(next);
                  setStart(0);
                }}
              />
            </div>
            <div>
              {selected.slice(offset, offset + pageSize).map((row) => (
                <DownloadRow
                  key={(row.job ? "job:" : "sub:") + row.id}
                  row={row}
                  disabled={
                    !live ||
                    mutation.isPending ||
                    query.isError ||
                    (!!row.job && (!online || !row.job.tag))
                  }
                  run={() => mutation.mutate(row)}
                />
              ))}
              {!selected.length && (
                <EmptyState>
                  {rows.length ? "没有符合条件的下载任务" : "暂无订阅下载任务"}
                </EmptyState>
              )}
            </div>
            {selected.length > pageSize && (
              <Pager
                label="下载任务分页"
                offset={offset}
                pageSize={pageSize}
                total={selected.length}
                onChange={setStart}
              />
            )}
          </>
        )}
      </Stack>
    </section>
  );
}
