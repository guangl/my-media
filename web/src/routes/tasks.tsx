import { createFileRoute, Link } from "@tanstack/react-router";
import { memo, useEffect, useState } from "react";
import { Button, Group, NativeSelect } from "@mantine/core";
import { api } from "../api";
import type { Task } from "../gen/mymedia/v1/system_pb";
const labels: Record<string, string> = {
  all: "全部状态",
  queued: "等待中",
  running: "扫描中",
  completed: "已完成",
  failed: "失败",
  paused: "已暂停",
  cancelled: "已取消",
};
export const Route = createFileRoute("/tasks")({
  validateSearch: (v: Record<string, unknown>) => ({
    status: typeof v.status === "string" && Object.hasOwn(labels, v.status) ? v.status : "all",
    id: typeof v.id === "string" ? v.id : "",
  }),
  component: Tasks,
});
const TaskRow = memo(
  function TaskRow({ task, status }: { task: Task; status: string }) {
    return (
      <div className="line">
        <div>
          <Link to="/tasks" search={{ status, id: task.id }}>
            {task.library}
          </Link>
          <p>
            视频文件 {task.files} · 第 {task.attempts} 次执行
          </p>
          {task.reason && <p className="warn">{task.reason}</p>}
        </div>
        <b className={task.status === "failed" ? "warn" : "ok"}>{labels[task.status]}</b>
      </div>
    );
  },
  (a, b) => a.task.id === b.task.id && a.task.updated === b.task.updated && a.status === b.status,
);
function Tasks() {
  const { status, id } = Route.useSearch();
  const navigate = Route.useNavigate();
  const [tasks, setTasks] = useState<Task[]>();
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
          setTasks(snapshot.tasks);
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
  async function act(action: string) {
    try {
      setError("");
      await api.manageTask({ action, id });
    } catch {
      setError("操作失败，请检查连接及最新任务状态。");
    }
  }
  return (
    <main>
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
                    disabled={offline}
                    key={action}
                    variant="light"
                    color="teal"
                    onClick={() => void act(action)}
                  >
                    {label}
                  </Button>
                ))}
          </Group>
          {error && <p className="warn">{error}</p>}
        </section>
      )}
      <section>
        {filtered?.length ? (
          filtered.map((task) => <TaskRow key={task.id} task={task} status={status} />)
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
      <p>{task.updated}</p>
      <p className="warn">{task.reason}</p>
    </>
  ) : (
    <p>最近任务中未找到此记录。</p>
  );
}
