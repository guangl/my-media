import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Button, Checkbox, Group, NativeSelect, Progress, Text } from "@mantine/core";
import { useState } from "react";

const names = {
  metadata: "元数据刷新",
  subtitle: "字幕处理",
  segment: "片段分析",
  deep: "深度检查",
  file: "文件整理",
};
const states: Record<string, string> = {
  queued: "等待",
  paused: "已暂停",
  cancelled: "已取消",
  running: "执行中",
  failed: "失败",
  done: "完成",
  interrupted: "中断",
  stopped: "已停止",
};
type Kind = keyof typeof names;
type Limit = {
  kind: Kind;
  revision: number;
  slots: number;
  cooldown: number;
  idle?: boolean;
  retries?: number;
  delay?: number;
};
type Row = {
  kind: Kind;
  updated: string;
  status: string;
  detail: string;
  source: string;
  control: string | null;
  priority: number;
  failures: number;
  retry_at: string | null;
  progress: number | null;
  total: number | null;
  elapsed: number | null;
};
type Snapshot = { limits: Limit[]; recent: Row[] };
type Change = Limit | { kind: Kind; action: string; tokens: string[]; priority?: number };
const actions = [
  ["pause", "暂停", ["queued", "running"]],
  ["resume", "继续", ["paused"]],
  ["cancel", "取消任务", ["queued", "running", "paused"]],
  ["retry", "重试", ["failed", "cancelled"]],
] as const;
function WorkProgress({ row }: { row: Row }) {
  if (row.status !== "running" || !row.elapsed) return null;
  const elapsed = Math.floor(row.elapsed);
  if (!row.total || !row.progress)
    return (
      <Text size="sm" c="dimmed">
        已执行 {elapsed} 秒
      </Text>
    );
  const rate = row.progress / row.elapsed;
  const percent = Math.min(100, Math.floor((row.progress * 100) / row.total));
  return (
    <>
      <Progress value={percent} aria-label="处理进度" />
      <Text size="sm" c="dimmed">
        {percent}% · {rate.toFixed(2)}
        {row.kind === "deep" ? " 倍速" : " 段/秒"} · 预计还需{" "}
        {Math.max(0, Math.ceil((row.total - row.progress) / rate))} 秒
      </Text>
    </>
  );
}
const queryKey = ["background-jobs"];

async function read(change?: Change, signal?: AbortSignal): Promise<Snapshot> {
  const response = await fetch(
    "/manage/background",
    change
      ? {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify(change),
        }
      : { cache: "no-store", signal },
  );
  if (!response.ok) throw new Error("任务状态不可用");
  return response.json();
}

export function BackgroundJobs() {
  const cache = useQueryClient();
  const [kind, setKind] = useState<Kind>("subtitle");
  const [selected, setSelected] = useState<string[]>([]);
  const [pausedSlots, setPausedSlots] = useState<Partial<Record<Kind, number>>>({});
  const [priority, setPriority] = useState(0);
  const query = useQuery({
    queryKey,
    queryFn: ({ signal }) => read(undefined, signal),
    refetchInterval: 5000,
  });
  const mutation = useMutation({
    mutationFn: (next: Change) => read(next),
    onMutate: () => cache.cancelQueries({ queryKey }),
    onSuccess: (data) => {
      setSelected([]);
      cache.setQueryData(queryKey, data);
    },
    onSettled: () => cache.invalidateQueries({ queryKey }),
  });
  const limit = query.data?.limits.find((row) => row.kind === kind);
  const rows = query.data?.recent.filter((row) => row.kind === kind);
  const busy = mutation.isPending || query.isError;
  const chosen = rows?.filter((row) => row.control && selected.includes(row.control)) ?? [];
  const current = chosen.length > 0 && chosen.length === selected.length;
  const eligible = (statuses: readonly string[]) =>
    !busy && current && chosen.every((row) => statuses.includes(row.status));
  return (
    <section className="panel">
      <Group>
        <h2>后台任务</h2>
        <NativeSelect
          aria-label="后台类型"
          value={kind}
          data={Object.entries(names).map(([value, label]) => ({ value, label }))}
          onChange={(event) => {
            setSelected([]);
            setKind(event.currentTarget.value as Kind);
          }}
        />
        {limit && (
          <>
            <NativeSelect
              aria-label="任务间隔"
              value={String(limit.cooldown)}
              disabled={mutation.isPending || query.isError}
              data={[...new Set([0, 30, 60, 300, 1800, 3600, limit.cooldown])].map((n) => ({
                value: String(n),
                label: n ? "间隔 " + n + " 秒" : "无额外间隔",
              }))}
              onChange={(e) =>
                mutation.mutate({ ...limit, cooldown: Number(e.currentTarget.value) })
              }
            />
            {kind !== "file" && (
              <NativeSelect
                aria-label="并发数量"
                disabled={busy || !limit.slots}
                value={String(limit.slots || pausedSlots[kind] || 1)}
                data={[1, 2, 3, 4].map((n) => ({
                  label: "并发 " + n + " 项",
                  value: String(n),
                }))}
                onChange={(e) =>
                  mutation.mutate({ ...limit, slots: Number(e.currentTarget.value) })
                }
              />
            )}
            <Button
              variant="light"
              disabled={busy}
              onClick={() => {
                if (limit.slots) setPausedSlots((old) => ({ ...old, [kind]: limit.slots }));
                mutation.mutate({ ...limit, slots: limit.slots ? 0 : (pausedSlots[kind] ?? 1) });
              }}
            >
              {limit.slots ? "暂停接单" : "恢复接单"}
            </Button>
            {kind !== "file" && (
              <>
                <NativeSelect
                  aria-label="播放期间"
                  disabled={busy}
                  value={limit.idle ? "idle" : "slow"}
                  data={[
                    { label: "仅空闲时执行", value: "idle" },
                    { label: "播放时降至一项", value: "slow" },
                  ]}
                  onChange={(e) =>
                    mutation.mutate({ ...limit, idle: e.currentTarget.value === "idle" })
                  }
                />
                <NativeSelect
                  aria-label="失败重试"
                  disabled={busy}
                  value={String(limit.retries)}
                  data={[0, 1, 2, 3, 4, 5].map((n) => ({
                    label: n ? "重试 " + n + " 次" : "不自动重试",
                    value: String(n),
                  }))}
                  onChange={(e) =>
                    mutation.mutate({ ...limit, retries: Number(e.currentTarget.value) })
                  }
                />
                {limit.delay && !!limit.retries && (
                  <NativeSelect
                    aria-label="重试间隔"
                    disabled={busy}
                    value={String(limit.delay)}
                    data={[...new Set([5, 30, 60, 300, 900, 1800, 3600, limit.delay])].map((n) => ({
                      label: n + " 秒后重试",
                      value: String(n),
                    }))}
                    onChange={(e) =>
                      mutation.mutate({ ...limit, delay: Number(e.currentTarget.value) })
                    }
                  />
                )}
              </>
            )}
          </>
        )}
      </Group>
      <p>
        {kind === "file"
          ? "文件整理需在间隔结束后手动确认，不会自动重试。"
          : "暂停接单允许当前任务完成。单项暂停后从头继续。深检与片段分析共享并发名额，合计取两者上限的较大值。"}
      </p>
      {kind !== "file" && !!rows?.length && (
        <Group gap="xs">
          <Button
            size="xs"
            variant="subtle"
            onClick={() =>
              setSelected(
                selected.length
                  ? []
                  : rows.flatMap((row) =>
                      row.control && row.status !== "done" ? [row.control] : [],
                    ),
              )
            }
          >
            {selected.length ? "清空选择 (" + selected.length + ")" : "全选未完成"}
          </Button>
          {actions.map(([action, label, statuses]) => (
            <Button
              key={action}
              size="xs"
              variant="light"
              disabled={!eligible(statuses)}
              onClick={() => mutation.mutate({ kind, tokens: selected, action })}
            >
              {label}
            </Button>
          ))}
          <NativeSelect
            aria-label="优先级"
            value={String(priority)}
            data={Array.from({ length: 21 }, (_, i) => ({
              value: String(10 - i),
              label: "优先级 " + (10 - i),
            }))}
            onChange={(e) => setPriority(Number(e.currentTarget.value))}
          />
          <Button
            size="xs"
            variant="light"
            disabled={!eligible(["queued", "paused"])}
            onClick={() =>
              mutation.mutate({ kind, tokens: selected, action: "priority", priority })
            }
          >
            设定优先级
          </Button>
          {!!selected.length && !current && <Text size="sm">任务状态已变化，请重新选择。</Text>}
        </Group>
      )}
      {query.isError && <p className="warn">无法刷新后台任务</p>}
      {mutation.isError && <p className="warn">修改未确认，请核对最新设置。</p>}
      {rows?.length === 0 && <p>暂无{names[kind]}记录</p>}
      {rows?.map((row) => (
        <div
          className="line"
          key={row.control ?? row.updated + row.source}
          style={{ overflowWrap: "anywhere" }}
        >
          {row.control && row.status !== "done" && (
            <Checkbox
              aria-label={"选择 " + row.source}
              disabled={busy}
              checked={selected.includes(row.control)}
              onChange={() => {
                const token = row.control;
                if (token)
                  setSelected((prev) =>
                    prev.includes(token) ? prev.filter((v) => v !== token) : [...prev, token],
                  );
              }}
            />
          )}
          <div style={{ flex: 1, minWidth: 0 }}>
            <strong>{states[row.status] ?? row.status}</strong> {row.source} · {row.detail} ·{" "}
            {new Date(row.updated).toLocaleString()}
            {row.control && <> · 优先级 {row.priority}</>}
            {row.retry_at && row.status === "queued" && (
              <>
                {" "}
                · 第 {row.failures} 次重试 {new Date(row.retry_at).toLocaleString()}
              </>
            )}
            <WorkProgress row={row} />
          </div>
        </div>
      ))}
    </section>
  );
}
