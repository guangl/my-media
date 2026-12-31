import { Button, Group, Popover, Progress, Select, Stack } from "@mantine/core";
import { useMutation, useQuery } from "@tanstack/react-query";
import { Info, RefreshCw, RotateCcw } from "lucide-react";
import { useMemo, useState } from "react";
import { subscriptionRequest } from "../../../api/client";
import type { Snapshot } from "../../subscriptions/model";
import { subscriptionOptions } from "../../subscriptions/queries";
import { UpgradeButton } from "../../quality/UpgradeButton";
import { EmptyState } from "../../ui/EmptyState";
import { Notice } from "../../ui/Notice";
import { Pager } from "../../ui/Pager";
import { SearchField } from "../../ui/SearchField";
import {
  actions,
  downloadFilters,
  downloadRows,
  downloadTimes,
  scanProgress,
  sources,
  transferProgress,
} from "./model";
import type { Download, DownloadGroup, DownloadSource } from "./model";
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
  const upgradeId = row.type !== "画质升级" ? job?.movieId : undefined;
  const progress =
    job && group !== "已结束" && !job.tag?.startsWith("result-")
      ? transferProgress(job)
      : undefined;
  return (
    <article className="downloadRow" data-group={group} aria-label={title}>
      <div className="downloadInfo">
        <Group gap="xs">
          <span className="downloadState">{status}</span>
          <small>
            {[
              row.type,
              job?.monthly === true ? "月检" : job?.monthly === false ? "非月检" : undefined,
              job?.downloader,
              ...(job ? downloadTimes(job, date.format) : []),
            ]
              .filter(Boolean)
              .join(" · ")}
          </small>
        </Group>
        <strong>{title}</strong>
        {detail && <small>{detail}</small>}
      </div>
      {progress && (
        <div className="downloadProgress">
          <small>{progress.label}</small>
          <Progress
            value={progress.value}
            aria-label={title + (row.type === "画质升级" ? " 画质升级进度" : " 下载进度")}
            animated={["待核验", "核验中", "正在替换"].includes(status)}
          />
        </div>
      )}
      {(upgradeId || action) && (
        <Group className="downloadActions" justify="flex-end" gap="xs">
          {upgradeId && <UpgradeButton itemId={upgradeId} />}
          {action && (
            <Button variant="default" size="sm" disabled={disabled} onClick={run}>
              {actions[action]}
            </Button>
          )}
        </Group>
      )}
    </article>
  );
}

function QualityScan({
  scan,
  live,
}: {
  scan: NonNullable<Snapshot["qualityScan"]>;
  live: boolean;
}) {
  const progress = scanProgress(scan);
  const status = !live
    ? "已暂停"
    : scan.checked < scan.total
      ? "检查中"
      : scan.pending
        ? "等待升级完成"
        : "本月检查完成";
  return (
    <div className="qualityScan">
      <div className="scanSummary">
        <div className="scanHeading">
          <strong>画质升级月检</strong>
          <span>{scan.month.replace(/^(\d{4})-0?(\d+)$/, "$1 年 $2 月")}</span>
          <span className="scanStatus">{status}</span>
        </div>
        <div className="scanCompletion">
          <span>
            已检查 {scan.checked} / {scan.total}
          </span>
          <strong>{progress.label}</strong>
        </div>
        {(scan.recheckTotal ?? 0) > 0 && (
          <div style={{ gridColumn: "1 / -1" }}>
            历史复查已结算 {(scan.recheckTotal ?? 0) - (scan.recheckRemaining ?? 0)} /{" "}
            {scan.recheckTotal}
            {" · "}待检查 {(scan.recheckRemaining ?? 0) - (scan.recheckPending ?? 0)}
            {" · "}待升级 {scan.recheckPending ?? 0}
          </div>
        )}
        <Progress value={progress.value} size={6} aria-label="画质升级月检进度" />
      </div>
      <div className="scanTotals">
        <div>
          已升级<strong>{scan.upgraded}</strong>
        </div>
        <div>
          待升级<strong>{scan.pending}</strong>
        </div>
        <div>
          未升级<strong>{progress.unchanged}</strong>
        </div>
        <Popover
          width="min(290px, 85vw)"
          position="bottom-end"
          shadow="md"
          withArrow
          trapFocus
          returnFocus
        >
          <Popover.Target>
            <button type="button" aria-label={`月检失败 ${scan.failed} 项，查看说明`}>
              <span>
                累计失败 <Info size={14} aria-hidden />
              </span>
              <strong className={scan.failed ? "scanWarning" : undefined}>{scan.failed}</strong>
            </button>
          </Popover.Target>
          <Popover.Dropdown>
            <strong>本月累计失败 {scan.failed} 项</strong>
            <p className="scanExplanation">
              资源查询失败、文件不可用、下载超时或新版核验未通过都会计入。未升级包括未匹配到正片、候选不合格和历史排除，可查看最近记录中的原因。在「历史失败」查看已结束的失败记录。后续升级成功也会保留原记录，累计数不回减。单独发起的手动检查不计入月检。
            </p>
          </Popover.Dropdown>
        </Popover>
      </div>
    </div>
  );
}

export function Downloads() {
  const [search, setSearch] = useState("");
  const [downloader, setDownloader] = useState("");
  const [source, setSource] = useState<DownloadSource>("");
  const [reason, setReason] = useState("");
  const [group, setGroup] = useState<DownloadGroup>("全部");
  const [status, setStatus] = useState("");
  const [start, setStart] = useState(0);
  const query = useQuery({ ...subscriptionOptions, refetchInterval: 10000 });
  const data = query.data;
  const scan = data?.qualityScan;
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
  const { groupOptions, statusOptions, downloaderOptions, reasonOptions, selected } = useMemo(
    () => downloadFilters(rows, group, status, { search, downloader, source, reason }),
    [rows, group, status, search, downloader, source, reason],
  );
  const filtered = search || downloader || source || reason || status || group !== "全部";
  const offset = Math.min(start, Math.max(0, Math.ceil(selected.length / pageSize) - 1) * pageSize);
  function selectGroup(next: DownloadGroup) {
    setGroup(next);
    setStatus("");
    setReason("");
    setStart(0);
  }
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
          {data && (
            <span className="downloadSchedule">
              {data.preview
                ? "仅模拟"
                : live
                  ? "每 " + data.interval + " 分钟检查订阅"
                  : "调度已暂停"}
            </span>
          )}
          <Button
            variant="default"
            aria-label="刷新状态"
            size="sm"
            leftSection={<RefreshCw size={15} aria-hidden />}
            disabled={query.isFetching}
            onClick={() => void query.refetch()}
          >
            <span className="refreshLabel">刷新状态</span>
          </Button>
        </div>
        {scan && scan.total > 0 && <QualityScan scan={scan} live={!!live} />}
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
                onChange={(next) => next && selectGroup(next)}
              />
              <Select<DownloadSource>
                aria-label="任务来源"
                value={source}
                data={[
                  { value: "", label: "全部来源" },
                  ...sources.map((value) => ({ value, label: value })),
                ]}
                onChange={(next) => {
                  setSource(next ?? "");
                  setStart(0);
                }}
              />
              <Select
                aria-label="下载器"
                value={downloader}
                data={downloaderOptions}
                onChange={(next) => {
                  setDownloader(next ?? "");
                  setStart(0);
                }}
              />
              <Select
                aria-label="具体状态"
                value={status}
                data={statusOptions}
                onChange={(next) => {
                  setStatus(next ?? "");
                  setReason("");
                  setStart(0);
                }}
              />
              <SearchField
                aria-label="搜索下载任务"
                placeholder="搜索作品"
                value={search}
                onChange={(next) => {
                  setSearch(next);
                  setStart(0);
                }}
              />
            </div>
            {!!reasonOptions.length && (
              <div className="downloadStates failureSummary" role="group" aria-label="失败原因">
                <strong>失败原因</strong>
                {reasonOptions.map(({ value, count }) => (
                  <button
                    type="button"
                    key={value}
                    aria-pressed={reason === value}
                    onClick={() => {
                      setReason(reason === value ? "" : value);
                      setStart(0);
                    }}
                  >
                    {value} <span>{count}</span>
                  </button>
                ))}
              </div>
            )}
            {filtered && (
              <Group gap="xs" justify="space-between">
                <small role="status">
                  符合条件 {selected.length} / {rows.length} 项
                </small>
                <Button
                  variant="subtle"
                  size="sm"
                  leftSection={<RotateCcw size={15} aria-hidden />}
                  onClick={() => {
                    selectGroup("全部");
                    setSearch("");
                    setSource("");
                    setDownloader("");
                  }}
                >
                  清除筛选
                </Button>
              </Group>
            )}
            <div className="downloadList">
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
