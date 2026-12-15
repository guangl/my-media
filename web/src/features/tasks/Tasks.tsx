import { BackgroundJobs } from "./BackgroundJobs";
import { mergeSnapshot, updateSelection } from "./snapshots";
import { Link } from "@tanstack/react-router";
import { useCallback, useEffect, useState } from "react";
import { Button, Group, NativeSelect, Checkbox } from "@mantine/core";
import { api } from "../../api/client";
import type { Task } from "../../gen/mymedia/v1/system_pb";
import { labels } from "./taskLabels";
import { TaskRow } from "./TaskRow";
import { StackDetail } from "./StackDetail";

export function Tasks({
  status,
  id,
  onStatusChange,
}: {
  status: string;
  id: string;
  onStatusChange: (value: string) => void;
}) {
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
      if (batch) setChosen((current) => updateSelection(current, ids, false));
    } catch {
      setError("操作失败，未提交更改。请检查所有选中任务的状态及连接。");
    } finally {
      setBusy(false);
    }
  }
  return (
    <main className="tasks">
      {!id && <BackgroundJobs />}
      <div className="heading">
        <h1>扫描任务</h1>
        <NativeSelect
          aria-label="任务状态"
          value={status}
          data={Object.entries(labels).map(([value, label]) => ({ value, label }))}
          onChange={(e) => onStatusChange(e.currentTarget.value)}
        />
      </div>
      {offline && <p className="warn">无法获取最新状态，正在重连。请检查配置及数据库连接。</p>}
      {id && (
        <section className="panel">
          {tasks ? <StackDetail task={selected} /> : <p>正在读取任务详情…</p>}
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
              setChosen((current) =>
                updateSelection(
                  current,
                  filtered.map((t) => t.id),
                  ids.length !== filtered.length,
                ),
              )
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
