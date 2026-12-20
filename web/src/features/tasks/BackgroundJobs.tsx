import { More } from "../catalog/Works";
import { useQueries, useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Button, Checkbox, Group, Select, Progress, Text, Stack } from "@mantine/core";
import { useState } from "react";

const names = {
  metadata: "元数据刷新",
  subtitle: "画面核查与字幕处理",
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
  available?: number;
  scanning?: boolean;
  blocked?: boolean;
  kind: Kind;
  updated: string;
  status: string;
  detail: string;
  source: string;
  control: string | null;

  failures: number;
  retry_at: string | null;
  progress: number | null;
  total: number | null;
  elapsed: number | null;
};
type Snapshot = { speed?: number; pending?: number; limits: Limit[]; recent: Row[] };
type Change = Limit | { kind: Kind; action: string; tokens: string[] };
const groups = [
  ["running", "执行中"],
  ["queued", "等待中"],
  ["paused", "已暂停"],
  ["attention", "需要处理"],
  ["done", "已完成"],
  ["cancelled", "已取消"],
] as const;
function bucket(status: string) {
  if (status === "completed") return "done";
  return groups.some(([key]) => key === status) ? status : "attention";
}
const actions = [
  ["pause", "暂停", ["queued", "running"]],
  ["resume", "继续", ["paused"]],
  ["cancel", "取消任务", ["queued", "running", "paused"]],
  ["retry", "重试", ["failed", "cancelled"]],
] as const;
function WorkProgress({ row }: { row: Row }) {
  const frames = row.detail.match(/^画面核查\s*(\d+)\s*\/\s*(\d+)$/);
  const done = frames ? Number(frames[1]) : (row.progress ?? 0);
  const total = frames ? Number(frames[2]) : (row.total ?? 0);
  const percent = total > 0 ? Math.min(100, Math.floor((100 * done) / total)) : null;
  return (
    <span className="jobMetrics">
      <span className="jobPhase">{frames ? "画面核查" : row.detail || "处理中"}</span>
      {percent !== null && (
        <>
          <Progress value={percent} aria-label="处理进度" />
          <b>{frames ? done + " / " + total : percent + "%"}</b>
        </>
      )}
      <span className="jobClock">
        {row.elapsed != null ? "已用 " + Math.floor(row.elapsed) + " 秒" : "刚开始"}
      </span>
    </span>
  );
}
const queryKey = ["background-jobs"];

async function read(change?: Change, signal?: AbortSignal, suffix = ""): Promise<Snapshot> {
  const response = await fetch(
    "/manage/background" + suffix,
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

  const [pages, setPages] = useState<{ group: string; offset: number }[]>([]);
  const extra = useQueries({
    queries: pages.map(({ group, offset }) => ({
      queryKey: [...queryKey, kind, group, offset],
      queryFn: ({ signal }) =>
        read(undefined, signal, "?kind=" + kind + "&bucket=" + group + "&offset=" + offset),
      refetchInterval: 5000,
    })),
  });
  const query = useQuery({
    queryKey: [...queryKey, kind],
    queryFn: ({ signal }) => read(undefined, signal, "?kind=" + kind),
    refetchInterval: 5000,
  });
  const mutation = useMutation({
    mutationFn: (next: Change) => read(next),
    onMutate: () => cache.cancelQueries({ queryKey }),
    onSuccess: (data) => {
      setSelected([]);
      setPages([]);
      cache.setQueryData([...queryKey, kind], data);
    },
    onSettled: () => cache.invalidateQueries({ queryKey }),
  });
  const limit = query.data?.limits.find((row) => row.kind === kind);
  const seen = new Set<string>();
  const rows =
    query.data &&
    [...query.data.recent, ...extra.flatMap((q) => q.data?.recent ?? [])].filter((row) => {
      if (row.kind !== kind || (row.control && seen.has(row.control))) return false;
      if (row.control) seen.add(row.control);
      return true;
    });
  const selectable = rows?.filter((row) => row.control && bucket(row.status) !== "done");
  const busy = mutation.isPending || query.isError;
  const chosen = rows?.filter((row) => row.control && selected.includes(row.control)) ?? [];
  const current = chosen.length > 0 && chosen.length === selected.length;
  const eligible = (statuses: readonly string[]) =>
    !busy && current && chosen.every((row) => statuses.includes(row.status));
  return (
    <section className="panel">
      <Group justify="space-between">
        <h2>后台任务</h2>
        {query.data && (
          <Text size="sm" c="dimmed">
            {pace(query.data.speed ?? 0, query.data.pending ?? 0)}
          </Text>
        )}
        {limit?.slots === 0 && (
          <Text size="sm" c="orange">
            已暂停接单
          </Text>
        )}
      </Group>
      <div className="jobOptions">
        <Select
          label="后台类型"
          allowDeselect={false}
          value={kind}
          data={Object.entries(names).map(([value, label]) => ({ value, label }))}
          onChange={(next) => {
            setSelected([]);
            setPages([]);
            if (next) setKind(next as Kind);
          }}
        />
        {limit && (
          <>
            <Select
              label="任务间隔"
              value={String(limit.cooldown)}
              disabled={mutation.isPending || query.isError}
              data={[...new Set([0, 30, 60, 300, 1800, 3600, limit.cooldown])].map((n) => ({
                value: String(n),
                label: n ? "间隔 " + n + " 秒" : "无额外间隔",
              }))}
              onChange={(next) => mutation.mutate({ ...limit, cooldown: Number(next ?? "") })}
            />
            <Button
              variant="light"
              disabled={busy}
              onClick={() => {
                mutation.mutate({ ...limit, slots: limit.slots ? 0 : -1 });
              }}
            >
              {kind === "file"
                ? limit.slots
                  ? "暂停新操作"
                  : "允许新操作"
                : limit.slots
                  ? "暂停接单"
                  : "恢复接单"}
            </Button>
            {kind !== "file" && (
              <>
                <Select
                  label="播放期间"
                  disabled={busy}
                  value={limit.idle ? "idle" : "slow"}
                  data={[
                    { label: "仅空闲时执行", value: "idle" },
                    { label: "播放时降至一项", value: "slow" },
                  ]}
                  onChange={(next) => mutation.mutate({ ...limit, idle: (next ?? "") === "idle" })}
                />
                <Select
                  label="失败重试"
                  disabled={busy}
                  value={String(limit.retries)}
                  data={[0, 1, 2, 3, 4, 5].map((n) => ({
                    label: n ? "重试 " + n + " 次" : "不自动重试",
                    value: String(n),
                  }))}
                  onChange={(next) => mutation.mutate({ ...limit, retries: Number(next ?? "") })}
                />
                {limit.delay && !!limit.retries && (
                  <Select
                    label="重试间隔"
                    disabled={busy}
                    value={String(limit.delay)}
                    data={[...new Set([5, 30, 60, 300, 900, 1800, 3600, limit.delay])].map((n) => ({
                      label: n + " 秒后重试",
                      value: String(n),
                    }))}
                    onChange={(next) => mutation.mutate({ ...limit, delay: Number(next ?? "") })}
                  />
                )}
              </>
            )}
          </>
        )}
      </div>
      {kind === "file" && <p>文件整理每次只执行一项。暂停后，正在执行的操作会继续完成。</p>}
      {kind === "deep" && (
        <p>全片解码，检查黑屏、画面冻结、静音、音画起始时间偏差，以及封装、时间戳和解码异常。</p>
      )}
      {kind !== "file" && !!selectable?.length && (
        <Group gap="xs">
          <Button
            size="xs"
            variant="subtle"
            onClick={() =>
              setSelected(
                selected.length
                  ? []
                  : selectable
                      .slice(0, 100)
                      .flatMap((row) =>
                        row.control && row.status !== "done" ? [row.control] : [],
                      ),
              )
            }
          >
            {selected.length
              ? "清空选择 (" + selected.length + ")"
              : selectable.length > 100 ||
                  rows?.some((r) => bucket(r.status) !== "done" && (r.available ?? 0) > 100)
                ? "选择前 100 项"
                : "全选未完成"}
          </Button>
          {!!selected.length && (
            <>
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
            </>
          )}
          {!!selected.length && !current && <Text size="sm">任务状态已变化。</Text>}
        </Group>
      )}
      {query.isError && <p className="warn">无法刷新后台任务</p>}
      {mutation.isError && <p className="warn">更改未完成。</p>}
      {rows?.length === 0 && (
        <p>
          {kind === "file"
            ? "暂无文件整理记录。确认执行后才会显示，预览不计入记录。"
            : `暂无${names[kind]}记录`}
        </p>
      )}
      {groups.map(([key, title]) => {
        const items = rows?.filter((row) => bucket(row.status) === key);
        if (!items?.length) return null;
        const total = items[0].available ?? items.length;
        const offset = 100 * (1 + pages.filter((p) => p.group === key).length);
        const next = extra[pages.findIndex((p) => p.group === key && p.offset === offset - 100)];
        return (
          <details
            key={kind + key}
            className={"jobGroup " + key}
            open={
              key === "running" || key === "attention" || (key === "queued" && items.length <= 5)
            }
          >
            <summary>
              {title} <span>{total}</span>
            </summary>
            {items.map((row) => (
              <div
                className="jobEntry"
                key={row.control ?? row.updated + row.source}
                style={{ overflowWrap: "anywhere" }}
              >
                {row.control && key !== "done" && (
                  <Checkbox
                    aria-label={"选择 " + row.source}
                    disabled={busy || (selected.length >= 100 && !selected.includes(row.control))}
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
                  <details className="jobDetail">
                    <summary>
                      <strong>{row.source?.split("/").pop() || names[kind]}</strong>
                      {key === "running" ? (
                        <WorkProgress row={row} />
                      ) : (
                        <time dateTime={row.updated}>
                          {new Date(row.updated).toLocaleString("zh-CN", {
                            month: "2-digit",
                            day: "2-digit",
                            hour: "2-digit",
                            minute: "2-digit",
                          })}
                        </time>
                      )}
                    </summary>
                    <div className="jobPath">
                      <span>文件路径</span>
                      <code>{row.source}</code>
                    </div>
                    {key !== "attention" &&
                      key !== "running" &&
                      !(kind === "metadata" && row.retry_at && row.status === "queued") && (
                        <p>{row.detail}</p>
                      )}
                  </details>
                  {key === "attention" && (
                    <span className="warn">
                      {states[row.status] ?? row.status} · {row.detail}
                    </span>
                  )}
                  {row.blocked && <small>等待前置任务完成</small>}
                  {row.scanning && <small>扫描结束后核查画面</small>}

                  {row.retry_at && row.status === "queued" && (
                    <Stack gap={3}>
                      {kind === "metadata" && row.detail && (
                        <Text size="sm" className="warn">
                          {row.detail}
                        </Text>
                      )}
                      <Text size="sm" c="dimmed">
                        {new Date(row.retry_at).toLocaleString("zh-CN")} 自动重试
                      </Text>
                    </Stack>
                  )}
                </div>
              </div>
            ))}
            {(offset < total || next?.isError) && (
              <More
                busy={!!next?.isPending}
                failed={!!next?.isError}
                load={() => {
                  if (next?.isError) void next.refetch();
                  else
                    setPages((old) =>
                      old.some((p) => p.group === key && p.offset === offset)
                        ? old
                        : [...old, { group: key, offset }],
                    );
                }}
              />
            )}
          </details>
        );
      })}
    </section>
  );
}

export function pace(speed: number, pending: number) {
  if (!pending) return "";
  if (speed <= 0) return "等待完成首项后估算速度";
  return (
    "近 5 分钟平均 " +
    speed.toFixed(1) +
    " 项/分钟 · 预计还需 " +
    Math.ceil(pending / speed) +
    " 分钟"
  );
}
