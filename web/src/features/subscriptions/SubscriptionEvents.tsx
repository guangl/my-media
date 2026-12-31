import { Button, Group, Stack, Text, TextInput } from "@mantine/core";
import { useQuery } from "@tanstack/react-query";
import { Download, Pause, Play, RotateCcw } from "lucide-react";
import { useMemo, useState } from "react";
import { EmptyState } from "../ui/EmptyState";
import { Notice } from "../ui/Notice";
import { Pager } from "../ui/Pager";
import { SearchField } from "../ui/SearchField";
import { downloadEvents, eventTime, filterEvents } from "./history/records";
import type { Snapshot } from "./model";
import { subscriptionOptions } from "./queries";
import "./history/history.css";

const pageSize = 20;
const all = { keyword: "", from: "", until: "" };

export function SubscriptionEvents() {
  const [filters, setFilters] = useState(all);
  const [start, setStart] = useState(0);
  // Another observer or an in-flight request can update the shared cache while reading.
  const [frozen, setFrozen] = useState<Snapshot["events"]>();
  const query = useQuery({ ...subscriptionOptions, enabled: !frozen, refetchInterval: 30000 });
  const events = frozen ?? query.data?.events;
  const matches = useMemo(() => filterEvents(events ?? [], filters), [events, filters]);
  const filtered = !!(filters.keyword || filters.from || filters.until);
  const count = matches?.length ?? 0;
  const offset = Math.min(start, Math.max(0, Math.ceil(count / pageSize) - 1) * pageSize);

  function update(next: Partial<typeof filters>) {
    setFilters({ ...filters, ...next });
    setStart(0);
  }
  function toggleRefresh() {
    if (frozen) {
      setFrozen(undefined);
      void query.refetch({ cancelRefetch: false });
    } else {
      setFrozen(events);
    }
  }
  return (
    <section className="panel eventHistory">
      <Stack gap="sm">
        <Group justify="space-between" gap="sm">
          <Group gap="sm">
            <h2>订阅运行记录</h2>
            {events && (
              <Text size="sm" c="var(--muted)" role="status">
                {frozen ? "已暂停刷新" : "每 30 秒刷新"}
              </Text>
            )}
          </Group>
          {events && (
            <Group gap="xs">
              <Button
                variant={frozen ? "light" : "default"}
                leftSection={
                  frozen ? <Play size={15} aria-hidden /> : <Pause size={15} aria-hidden />
                }
                onClick={toggleRefresh}
              >
                {frozen ? "恢复刷新" : "暂停刷新"}
              </Button>
              <Button
                variant="default"
                leftSection={<Download size={15} aria-hidden />}
                disabled={!count}
                onClick={() => matches && downloadEvents(matches)}
              >
                导出筛选结果
              </Button>
            </Group>
          )}
        </Group>
        {!frozen && query.isError ? (
          <Notice
            kind="error"
            action={{
              label: "重新连接",
              onClick: () => void query.refetch(),
              disabled: query.isFetching,
            }}
          >
            {query.error.message}
            {events && "，当前显示上次读取的记录。"}
          </Notice>
        ) : (
          !events && <Notice>正在读取订阅运行记录…</Notice>
        )}
        {events && (
          <>
            <div className="eventFilters">
              <SearchField
                label="搜索运行记录"
                placeholder="作品名、消息或任务编号"
                autoComplete="off"
                value={filters.keyword}
                onChange={(keyword) => update({ keyword })}
              />
              <TextInput
                type="datetime-local"
                label="起始时间"
                value={filters.from}
                onChange={(e) => update({ from: e.currentTarget.value })}
              />
              <TextInput
                type="datetime-local"
                label="结束时间（不含）"
                value={filters.until}
                onChange={(e) => update({ until: e.currentTarget.value })}
              />
            </div>
            <Group justify="space-between" gap="xs">
              <Text size="sm" c="var(--muted)" role="status">
                {filtered
                  ? matches && `匹配 ${count} / ${events.length} 条 · `
                  : `最近 ${events.length} 条（最多 500 条）· `}
                本地时间
              </Text>
              {filtered && (
                <Button
                  variant="subtle"
                  size="xs"
                  leftSection={<RotateCcw size={15} aria-hidden />}
                  onClick={() => update(all)}
                >
                  清除筛选
                </Button>
              )}
            </Group>
            {!matches ? (
              <Notice kind="error">结束时间需晚于起始时间。</Notice>
            ) : count ? (
              <ol className="eventRows" aria-label="订阅运行记录">
                {matches.slice(offset, offset + pageSize).map((event, i) => (
                  <li key={i}>
                    <span>{eventTime(event.at)}</span>
                    <span>{event.text}</span>
                  </li>
                ))}
              </ol>
            ) : (
              <EmptyState>
                {events.length ? "未找到符合条件的运行记录" : "暂无订阅运行记录"}
              </EmptyState>
            )}
            {count > pageSize && (
              <Pager
                label="运行记录分页"
                offset={offset}
                pageSize={pageSize}
                total={count}
                onChange={setStart}
              />
            )}
          </>
        )}
      </Stack>
    </section>
  );
}
