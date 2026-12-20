import { Maintenance } from "./Maintenance";
import { BackgroundJobs } from "./BackgroundJobs";
import { mergeSnapshot, updateSelection } from "./snapshots";
import { Link } from "@tanstack/react-router";
import { useCallback, useEffect, useState } from "react";
import { Button, Group, Select, Checkbox } from "@mantine/core";
import { api } from "../../api/client";
import type { Task } from "../../gen/mymedia/v1/system_pb";
import { actionableScans, scanActions, labels } from "./taskLabels";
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
  const lastScan = tasks?.find((t) => t.status === "completed");
  const selected = tasks?.find((t) => t.id === id);
  const filtered = tasks?.filter((t) => status === "all" || t.status === status);
  const valid = actionableScans(tasks ?? []);
  const selectable = valid.filter((t) => status === "all" || t.status === status);
  const ids = selectable.filter((t) => chosen.includes(t.id)).map((t) => t.id);
  async function act(action: string, targets?: string[]) {
    setBusy(true);
    try {
      setError("");
      await api.manageTask({ action, id, ids: targets ?? [] });
      if (targets) setChosen((current) => updateSelection(current, targets, false));
    } catch {
      setError("任务状态已变化或连接中断，本次操作未完成。");
    } finally {
      setBusy(false);
    }
  }
  return (
    <main className="tasks">
      {!id && <BackgroundJobs />}
      {!id && <Maintenance />}
      <div className="heading">
        <div>
          <h1>扫描任务</h1>
          <p>扫描只统计媒体文件。字幕检测和资料采集在后台独立运行。</p>
        </div>
        <Select
          aria-label="任务状态"
          value={status}
          data={Object.entries(labels).map(([value, label]) => ({ value, label }))}
          onChange={(next) => {
            setChosen([]);
            onStatusChange(next ?? "all");
          }}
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
              valid.includes(selected) &&
              scanActions
                .filter(([, , states]) => states.includes(selected.status))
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
        </section>
      )}
      {error && (
        <p className="warn" role="alert">
          {error}
        </p>
      )}
      {!id && selectable.length > 0 && (
        <Group mb="md">
          <Checkbox
            label={"全选可操作任务（" + selectable.length + "）"}
            checked={ids.length === selectable.length}
            indeterminate={ids.length > 0 && ids.length < selectable.length}
            onChange={() =>
              setChosen(ids.length === selectable.length ? [] : selectable.map((t) => t.id))
            }
          />
          {scanActions.map(([action, label, states]) => {
            const targets = selectable
              .filter((t) => ids.includes(t.id) && states.includes(t.status))
              .map((t) => t.id);
            return (
              targets.length > 0 && (
                <Button
                  key={action}
                  disabled={busy || offline}
                  variant="light"
                  onClick={() => act(action, targets)}
                >
                  批量{label}（{targets.length}）
                </Button>
              )
            );
          })}
        </Group>
      )}
      <section>
        {filtered?.length ? (
          filtered.map((task) => (
            <TaskRow
              key={task.id}
              selectable={!id && selectable.includes(task)}
              checked={ids.includes(task.id)}
              toggle={toggle}
              task={task}
              status={status}
            />
          ))
        ) : (
          <div className="line">
            <div style={{ flex: 1 }}>
              {!tasks
                ? "正在读取任务…"
                : status === "all"
                  ? "还没有扫描记录"
                  : "当前没有「" + labels[status] + "」的扫描任务"}
              {lastScan && (
                <p>
                  最近完成 · {lastScan.library} · {lastScan.files} 个视频 ·{" "}
                  {new Date(
                    lastScan.updated.replace(" ", "T").replace(/([+-]\d{2})$/, "$1:00"),
                  ).toLocaleString("zh-CN")}
                </p>
              )}
            </div>
            {tasks && status !== "all" && (
              <Button variant="default" onClick={() => onStatusChange("all")}>
                查看全部扫描（{tasks.length}）
              </Button>
            )}
          </div>
        )}
      </section>
      <p>显示最近 100 条任务。状态通过局域网自动更新。</p>
    </main>
  );
}
