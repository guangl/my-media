import { Button, Group, Popover, Progress, Stack } from "@mantine/core";
import { useMutation, useQuery } from "@tanstack/react-query";
import { Info, RefreshCw } from "lucide-react";
import { useMemo, useState } from "react";
import { subscriptionRequest } from "../../../api/client";
import type { Snapshot } from "../../subscriptions/model";
import { subscriptionOptions } from "../../subscriptions/queries";
import { UpgradeButton } from "../../quality/UpgradeButton";
import { EmptyState } from "../../ui/EmptyState";
import { Notice } from "../../ui/Notice";
import { Pager } from "../../ui/Pager";
import {
  actions,
  downloadRows,
  downloadTimes,
  progressJob,
  scanProgress,
  transferProgress,
  transferSummary,
} from "./model";
import type { Download, DownloadGroup } from "./model";
import { DownloadFilters } from "./filters/DownloadFilters";
import { defaults, downloadView, localDefaults, taskSource } from "./filters/model";
import type { Filters } from "./filters/model";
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
  const transfer = progressJob(row);
  const progress = transfer && transferProgress(transfer);
  return (
    <article className="downloadRow" data-group={group} aria-label={title}>
      <div className="downloadInfo">
        <Group gap="xs">
          <span className="downloadState">{status}</span>
          <small>
            {[
              row.type,
              row.type === "画质升级" && taskSource(row),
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
  showFailures,
}: {
  scan: NonNullable<Snapshot["qualityScan"]>;
  live: boolean;
  showFailures: () => void;
}) {
  const [open, setOpen] = useState(false);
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
          opened={open}
          onChange={setOpen}
          width="min(290px, 85vw)"
          position="bottom-end"
          shadow="md"
          withArrow
          trapFocus
          returnFocus
        >
          <Popover.Target>
            <button
              type="button"
              aria-label={`月检失败 ${scan.failed} 项，查看说明`}
              onClick={() => setOpen(!open)}
            >
              <span>
                累计失败 <Info size={14} aria-hidden />
              </span>
              <strong className={scan.failed ? "scanWarning" : undefined}>{scan.failed}</strong>
            </button>
          </Popover.Target>
          <Popover.Dropdown>
            <strong>本月累计失败 {scan.failed} 项</strong>
            <p className="scanExplanation">
              资源查询失败、文件不可用、下载超时或新版核验未通过都会计入。后续升级成功不回减累计数。手动检查不计入月检。未匹配到正片、候选不合格或历史排除归入「未升级」。
            </p>
            <p className="scanExplanation">
              列表只筛选有月检标记的历史失败记录，旧记录可能缺少标记，数量与本月累计可能不同。
            </p>
            <Button
              variant="light"
              fullWidth
              mt="sm"
              onClick={() => {
                setOpen(false);
                showFailures();
              }}
            >
              查看月检失败记录
            </Button>
          </Popover.Dropdown>
        </Popover>
      </div>
    </div>
  );
}

export function Downloads({
  group,
  onGroupChange,
}: {
  group: DownloadGroup;
  onGroupChange: (group: DownloadGroup) => void;
}) {
  const [filters, setFilters] = useState(localDefaults);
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
  const view = useMemo(() => downloadView(rows, { ...filters, group }), [rows, filters, group]);
  const selected = view.selected;
  const summary = useMemo(() => transferSummary(selected), [selected]);
  const offset = Math.min(start, Math.max(0, Math.ceil(selected.length / pageSize) - 1) * pageSize);
  function changeFilters({ group: next, ...patch }: Partial<Filters>) {
    if (next && next !== group) onGroupChange(next);
    setFilters((current) => ({ ...current, ...patch }));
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
        {scan && scan.total > 0 && (
          <QualityScan
            scan={scan}
            live={!!live}
            showFailures={() => changeFilters({ ...defaults, group: "历史失败", source: "月检" })}
          />
        )}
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
            <DownloadFilters filters={{ ...filters, group }} view={view} change={changeFilters} />
            {selected.length > 0 && (
              <div className="downloadSummary" role="group" aria-label="筛选结果传输概况">
                <span>共 {selected.length} 项</span>
                <span>下载中 {summary.downloading}</span>
                <span data-stalled={summary.stalled > 0}>停滞 {summary.stalled}</span>
                <span>
                  总速率 <strong>{summary.rate}</strong>
                </span>
              </div>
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
