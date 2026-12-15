import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Button, Group, NativeSelect } from "@mantine/core";
import { useState } from "react";

const names = { subtitle: "字幕处理", segment: "片段分析", deep: "深度检查", file: "文件整理" };
const states: Record<string, string> = {
  queued: "等待",
  running: "执行中",
  failed: "失败",
  done: "完成",
  interrupted: "中断",
  stopped: "已停止",
};
type Kind = keyof typeof names;
type Limit = { kind: Kind; revision: number; slots: number; cooldown: number };
type Snapshot = {
  limits: Limit[];
  recent: { kind: Kind; updated: string; status: string; detail: string; source: string }[];
};
const queryKey = ["background-jobs"];

async function read(change?: Limit, signal?: AbortSignal): Promise<Snapshot> {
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
  const query = useQuery({
    queryKey,
    queryFn: ({ signal }) => read(undefined, signal),
    refetchInterval: 5000,
  });
  const mutation = useMutation({
    mutationFn: (next: Limit) => read(next),
    onMutate: () => cache.cancelQueries({ queryKey }),
    onSuccess: (data) => cache.setQueryData(queryKey, data),
    onSettled: () => cache.invalidateQueries({ queryKey }),
  });
  const limit = query.data?.limits.find((row) => row.kind === kind);
  const rows = query.data?.recent.filter((row) => row.kind === kind);
  return (
    <section className="panel">
      <Group>
        <h2>后台任务</h2>
        <NativeSelect
          aria-label="后台类型"
          value={kind}
          data={Object.entries(names).map(([value, label]) => ({ value, label }))}
          onChange={(event) => setKind(event.currentTarget.value as Kind)}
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
            <Button
              variant="light"
              disabled={mutation.isPending || query.isError}
              onClick={() => mutation.mutate({ ...limit, slots: limit.slots ? 0 : 1 })}
            >
              {limit.slots ? "暂停接单" : "恢复接单"}
            </Button>
          </>
        )}
      </Group>
      <p>
        每类最多同时执行一项，深检与片段分析共享名额。暂停后允许当前任务完成。文件整理需在间隔结束后手动确认。
      </p>
      {query.isError && <p className="warn">无法刷新后台任务</p>}
      {mutation.isError && <p className="warn">修改未确认，请核对最新设置。</p>}
      {rows?.length === 0 && <p>暂无{names[kind]}记录</p>}
      {rows?.map((row) => (
        <div className="line" key={row.updated + row.source} style={{ overflowWrap: "anywhere" }}>
          <strong>{states[row.status] ?? row.status}</strong> {row.source} · {row.detail} ·{" "}
          {new Date(row.updated).toLocaleString()}
        </div>
      ))}
    </section>
  );
}
