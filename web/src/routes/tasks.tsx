import { mergeSnapshot } from "../snapshots";
import { createFileRoute, Link } from "@tanstack/react-router";
import { useCallback, memo, useEffect, useState } from "react";
import { Button, Group, NativeSelect, Checkbox } from "@mantine/core";
import { api } from "../api";
import type { Task } from "../gen/mymedia/v1/system_pb";
import { labels } from "../taskLabels";
export const Route = createFileRoute("/tasks")({
  validateSearch: (v: Record<string, unknown>) => ({
    status: typeof v.status === "string" && Object.hasOwn(labels, v.status) ? v.status : "all",
    id: typeof v.id === "string" ? v.id : "",
  }),
  component: Tasks,
});
const TaskRow = memo(
  function TaskRow({
    task,
    status,
    checked,
    toggle,
  }: {
    task: Task;
    status: string;
    checked: boolean;
    toggle: (id: string) => void;
  }) {
    return (
      <div className="line">
        <Checkbox
          aria-label={"选择 " + task.library}
          checked={checked}
          onChange={() => toggle(task.id)}
        />
        <div style={{ flex: 1 }}>
          <Link to="/tasks" search={{ status, id: task.id }}>
            {task.library}
          </Link>
          <p>
            视频文件 {task.files} · 已执行 {task.attempts} 次 · 优先级 {task.priority}
          </p>
          {task.reason && <p className="warn">{task.reason}</p>}
        </div>
        <b className={task.status === "failed" ? "warn" : task.status === "completed" ? "ok" : ""}>
          {labels[task.status]}
        </b>
      </div>
    );
  },
  (a, b) =>
    a.task.id === b.task.id &&
    a.task.updated === b.task.updated &&
    a.task.priority === b.task.priority &&
    a.status === b.status &&
    a.checked === b.checked,
);
function Tasks() {
  const { status, id } = Route.useSearch();
  const navigate = Route.useNavigate();
  const [tasks, setTasks] = useState<Task[]>();
  const [chosen, setChosen] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);
  const toggle = useCallback(
    (id: string) =>
      setChosen((old) => (old.includes(id) ? old.filter((v) => v !== id) : [...old, id])),
    [],
  );
  const [offline, setOffline] = useState(false);
  const [error, setError] = useState("");
  useEffect(() => {
    const controller = new AbortController();
    const signal = controller.signal;
    let timer: number;
    async function watch() {
      try {
        for await (const snapshot of api.watchTasks({}, { signal })) {
          if (signal.aborted) return;
          setTasks((old) => mergeSnapshot(old, snapshot.tasks));
          setOffline(false);
        }
      } catch {
        if (signal.aborted) return;
      }
      if (!signal.aborted) {
        setOffline(true);
        timer = window.setTimeout(watch, 2500);
      }
    }
    void watch();
    return () => {
      controller.abort();
      clearTimeout(timer);
    };
  }, []);
  const selected = tasks?.find((t) => t.id === id);
  const filtered = tasks?.filter((t) => status === "all" || t.status === status);
  const ids = (filtered ?? []).filter((t) => chosen.includes(t.id)).map((t) => t.id);
  async function act(action: string, batch = false, priority = 0) {
    setBusy(true);
    try {
      setError("");
      await api.manageTask({ action, id, ids: batch ? ids : [], priority });
      if (batch) setChosen([]);
    } catch {
      setError("操作失败，未提交更改。请检查所有选中任务的状态及连接。");
    } finally {
      setBusy(false);
    }
  }
  return (
    <main className="tasks">
      <div className="heading">
        <h1>扫描任务</h1>
        <NativeSelect
          aria-label="任务状态"
          value={status}
          data={Object.entries(labels).map(([value, label]) => ({ value, label }))}
          onChange={(e) => void navigate({ search: { status: e.currentTarget.value, id: "" } })}
        />
      </div>
      {offline && <p className="warn">无法获取最新状态，正在重连。请检查配置及数据库连接。</p>}
      {id && (
        <section className="panel">
          <StackDetail task={selected} />
          <Group mt="md">
            <Link to="/tasks" search={{ status, id: "" }}>
              返回列表
            </Link>
            {selected &&
              Object.entries({ pause: "暂停", resume: "继续", cancel: "取消", retry: "重试" })
                .filter(([action]) =>
                  action === "retry"
                    ? selected.status === "failed"
                    : action === "resume"
                      ? selected.status === "paused"
                      : action === "cancel"
                        ? ["queued", "running", "paused"].includes(selected.status)
                        : ["queued", "running"].includes(selected.status),
                )
                .map(([action, label]) => (
                  <Button
                    disabled={offline || busy}
                    key={action}
                    variant="light"
                    color="cyan"
                    onClick={() => void act(action)}
                  >
                    {label}
                  </Button>
                ))}
          </Group>
          {selected && ["queued", "paused"].includes(selected.status) && (
            <Group mt="md">
              <Button
                disabled={busy || offline}
                variant="subtle"
                onClick={() => act("priority", false, Math.min(10, selected.priority + 1))}
              >
                提高优先级
              </Button>
              <Button
                disabled={busy || offline}
                variant="subtle"
                onClick={() => act("priority", false, Math.max(-10, selected.priority - 1))}
              >
                降低优先级
              </Button>
            </Group>
          )}
        </section>
      )}
      {error && (
        <p className="warn" role="alert">
          {error}
        </p>
      )}
      {!!filtered?.length && (
        <Group mb="md">
          <Checkbox
            label={"全选当前列表（" + ids.length + "）"}
            checked={ids.length === filtered.length}
            indeterminate={ids.length > 0 && ids.length < filtered.length}
            onChange={() =>
              setChosen(ids.length === filtered.length ? [] : filtered.map((t) => t.id))
            }
          />
          {ids.length > 0 &&
            Object.entries({ pause: "暂停", resume: "继续", cancel: "取消", retry: "重试" }).map(
              ([action, label]) => (
                <Button
                  size="xs"
                  key={action}
                  disabled={busy || offline}
                  variant="light"
                  onClick={() => act(action, true)}
                >
                  批量{label}
                </Button>
              ),
            )}
        </Group>
      )}
      <section>
        {filtered?.length ? (
          filtered.map((task) => (
            <TaskRow
              key={task.id}
              checked={chosen.includes(task.id)}
              toggle={toggle}
              task={task}
              status={status}
            />
          ))
        ) : (
          <div className="line">{tasks ? "没有符合条件的任务" : "正在读取任务…"}</div>
        )}
      </section>
      <p>显示最近 100 条任务。状态通过局域网自动更新。</p>
    </main>
  );
}
function StackDetail({ task }: { task?: Task }) {
  return task ? (
    <>
      <h2>
        {task.library} · {labels[task.status]}
      </h2>
      <p>已统计 {task.files} 个视频文件</p>
      <p>
        目录 {task.completedRoots} / {task.totalRoots} · 优先级 {task.priority} ·{" "}
        {
          (
            {
              initial: "首次扫描",
              manual: "手动",
              recovery: "目录恢复",
              cron: "定时",
              event: "文件变化",
              reconcile: "周期核对",
            } as Record<string, string>
          )[task.trigger]
        }
      </p>
      {task.status === "running" && (
        <p>
          {task.speed.toFixed(1)} 个视频/秒 ·{" "}
          {task.etaSeconds ? "预计剩余 " + task.etaSeconds + " 秒" : "暂无剩余时间估计"}
        </p>
      )}
      {task.dependsOn && (
        <Link to="/tasks" search={{ status: "all", id: task.dependsOn }}>
          查看前置任务
        </Link>
      )}
      {task.retryAt && <p>最早重试时间 · {new Date(task.retryAt).toLocaleString("zh-CN")}</p>}
      <p>{task.updated}</p>
      <p className="warn">{task.reason}</p>
    </>
  ) : (
    <p>最近任务中未找到此记录。</p>
  );
}
