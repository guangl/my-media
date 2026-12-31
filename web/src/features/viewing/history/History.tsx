import { Button, Checkbox, Group, Modal, Progress, TextInput } from "@mantine/core";
import { useInfiniteQuery, useMutation, useQueryClient } from "@tanstack/react-query";
import type { InfiniteData, UseInfiniteQueryResult } from "@tanstack/react-query";
import { EyeOff, History as HistoryIcon, RefreshCw } from "lucide-react";
import { useMemo, useState } from "react";
import { api } from "../../../api/client";
import type { Viewing, WatchStateResponse } from "../../../gen/mymedia/v1/system_pb";
import { message } from "../../common/message";
import { EmptyState } from "../../ui/EmptyState";
import { FilterChips } from "../../ui/FilterChips";
import { Notice } from "../../ui/Notice";
import { Panel } from "../../ui/Panel";
import { AddBookmark } from "../bookmarks/AddBookmark";
import { formatTime } from "../shared/format";
import { canHide, historyByDay, historyRange, localDay, periods, selectionLimit } from "./model";
import type { Period } from "./model";
import { historyKey, historyQuery } from "./query";
import "./history.css";

const clock = new Intl.DateTimeFormat("zh-CN", {
  hour: "2-digit",
  minute: "2-digit",
  hour12: false,
});

export function History() {
  const today = localDay(new Date());
  const [period, setPeriod] = useState<Period>("all");
  const [first, setFirst] = useState(today);
  const [last, setLast] = useState(today);
  const range = historyRange(period, today, first, last);
  const query = useInfiniteQuery(historyQuery(range));
  return (
    <Panel
      title="观看记录"
      icon={HistoryIcon}
      actions={
        <Button
          variant="default"
          loading={query.isFetching && !query.isFetchingNextPage}
          disabled={!range || query.isFetching}
          leftSection={<RefreshCw size={16} aria-hidden />}
          onClick={() => void query.refetch()}
        >
          刷新
        </Button>
      }
    >
      <Group mb="md" gap="sm" align="end">
        <FilterChips label="观看日期" options={periods} value={period} onChange={setPeriod} />
        {period === "custom" && (
          <>
            <TextInput
              type="date"
              label="开始日期"
              value={first}
              min="1970-01-01"
              max={today}
              onChange={(e) => setFirst(e.currentTarget.value)}
            />
            <TextInput
              type="date"
              label="结束日期（含）"
              value={last}
              min={first || "1970-01-01"}
              max={today}
              onChange={(e) => setLast(e.currentTarget.value)}
            />
          </>
        )}
      </Group>
      {range ? (
        <Timeline key={period + ":" + range.historyFrom + ":" + range.historyUntil} query={query} />
      ) : (
        <Notice kind="warning">请选择有效日期，开始日期应不晚于结束日期，且不超过今天。</Notice>
      )}
    </Panel>
  );
}

function Timeline({ query }: { query: UseInfiniteQueryResult<InfiniteData<WatchStateResponse>> }) {
  const cache = useQueryClient();
  const total = query.data?.pages[0];
  const { sessions, days } = useMemo(() => historyByDay(query.data?.pages ?? []), [query.data]);
  const [selected, select] = useState<string[]>([]);
  const [confirming, confirm] = useState(false);
  const hide = useMutation({
    networkMode: "always",
    gcTime: 0,
    mutationFn: (ids: string[]) =>
      api.watchState({ action: "remove", sessions: ids }, { timeoutMs: 15000 }),
    onSuccess: () => {
      select([]);
      confirm(false);
      // Drop old pages even if the follow-up read fails.
      return cache.resetQueries({ queryKey: historyKey });
    },
  });
  const current = canHide(selected, sessions);
  const busy = query.isFetching || hide.isPending;
  function change(ids: string[]) {
    hide.reset();
    select(ids);
  }

  return (
    <div className="watchHistory">
      {total && (
        <Group className="historyTools" justify="space-between" gap="xs">
          <div className="historyTotals" role="status">
            <span>
              播放 <strong>{total.count}</strong> 次
            </span>
            <span>
              累计观看 <strong>{formatTime(total.elapsed)}</strong>
            </span>
          </div>
          <Group gap="xs">
            {selected.length ? (
              <>
                <Button variant="subtle" disabled={hide.isPending} onClick={() => change([])}>
                  清空选择
                </Button>
                <Button
                  variant="light"
                  color="red"
                  leftSection={<EyeOff size={16} aria-hidden />}
                  disabled={busy || !current || query.isRefetchError}
                  onClick={() => {
                    hide.reset();
                    confirm(true);
                  }}
                >
                  隐藏所选（{selected.length}）
                </Button>
              </>
            ) : (
              sessions.size > 0 && (
                <Button
                  variant="subtle"
                  disabled={busy || query.isRefetchError}
                  onClick={() => change([...sessions].slice(0, selectionLimit))}
                >
                  {sessions.size > selectionLimit ? "选择前 100 条" : "全选已加载"}
                </Button>
              )
            )}
          </Group>
        </Group>
      )}
      {hide.isSuccess && (
        <Notice kind="success" action={{ label: "关闭", onClick: () => hide.reset() }}>
          已隐藏 {hide.data.affected} 条观看记录。
        </Notice>
      )}
      {query.isPending && <Notice>正在读取观看记录…</Notice>}
      {query.isError && !query.isFetchNextPageError && (
        <Notice kind="error">无法更新观看记录，请点击刷新重试。</Notice>
      )}
      {selected.length > 0 && !current && (
        <Notice kind="warning">观看记录已变更，请清空选择后重新勾选。</Notice>
      )}
      {selected.length === selectionLimit && <Notice>每次最多选择 100 条记录。</Notice>}
      {query.isSuccess && !sessions.size && (
        <EmptyState icon={HistoryIcon}>所选日期内没有观看记录</EmptyState>
      )}
      {[...days].map(([day, records]) => (
        <div key={day} className="historyDay">
          <h3>
            <time dateTime={day}>{day}</time>
          </h3>
          {records.map((row) => {
            const checked = selected.includes(row.session);
            return (
              <HistoryEntry
                key={row.session}
                row={row}
                checked={checked}
                disabled={hide.isPending || (!checked && selected.length >= selectionLimit)}
                toggle={() =>
                  change(
                    checked
                      ? selected.filter((id) => id !== row.session)
                      : [...selected, row.session],
                  )
                }
              />
            );
          })}
        </div>
      ))}
      {query.hasNextPage && (
        <Group justify="center" mt="sm">
          <Button
            variant="light"
            disabled={busy}
            loading={query.isFetchingNextPage}
            onClick={() => void query.fetchNextPage()}
          >
            {query.isFetchNextPageError ? "加载失败，点击重试" : "加载更多"}
          </Button>
        </Group>
      )}
      <Modal
        centered
        opened={confirming}
        title={`隐藏 ${selected.length} 条观看记录？`}
        closeButtonProps={{ "aria-label": "关闭" }}
        onClose={() => {
          if (!hide.isPending) confirm(false);
        }}
      >
        <p>
          隐藏后，所有设备的观看记录和统计都将排除这些记录，无法恢复。播放进度和已看状态不受影响。
        </p>
        {(!current || query.isRefetchError) && (
          <Notice kind="warning">请先刷新并重新勾选记录。</Notice>
        )}
        {hide.isError && <Notice kind="error">{message(hide.error)}。请刷新后核对记录。</Notice>}
        <Group justify="flex-end" mt="md">
          <Button
            variant="default"
            data-autofocus
            disabled={hide.isPending}
            onClick={() => confirm(false)}
          >
            取消
          </Button>
          <Button
            color="red"
            loading={hide.isPending}
            disabled={busy || !current || query.isRefetchError || hide.isError}
            onClick={() => hide.mutate(selected)}
          >
            确认隐藏
          </Button>
        </Group>
      </Modal>
    </div>
  );
}

function HistoryEntry({
  row,
  checked,
  disabled,
  toggle,
}: {
  row: Viewing;
  checked: boolean;
  disabled: boolean;
  toggle: () => void;
}) {
  const started = clock.format(row.startedUnix * 1000);
  const title = row.title || "未命名视频";
  return (
    <article className="historyEntry" aria-label={title}>
      <Checkbox
        checked={checked}
        disabled={disabled}
        onChange={toggle}
        aria-label={`选择 ${started} 的《${title}》`}
      />
      <div className="historyInfo">
        <strong>{title}</strong>
        <p>
          {started} · {row.device || "未知设备"} · 观看 {formatTime(row.elapsed)}
          {row.speed > 0 && row.speed !== 1 && ` · ${row.speed} 倍速`}
        </p>
      </div>
      <div className="historyProgress">
        <span>
          {row.watched ? "已看完" : "播放到"} {formatTime(row.position)}
          {row.duration > 0 && " / " + formatTime(row.duration)}
        </span>
        {row.duration > 0 && (
          <Progress
            aria-label={title + " 播放进度"}
            size={5}
            value={Math.max(0, Math.min(100, (row.position / row.duration) * 100))}
          />
        )}
      </div>
      {row.itemId && <AddBookmark itemId={row.itemId} title={title} position={row.position} />}
    </article>
  );
}
