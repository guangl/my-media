import { mergeSnapshot } from "./snapshots";
import { Link } from "@tanstack/react-router";
import { useEffect, useState } from "react";
import { Button, Group } from "@mantine/core";
import { api } from "../../api/client";
import type { Task } from "../../gen/mymedia/v1/system_pb";
import { Notice } from "../ui/Notice";
import { actionableScans, scanActions } from "./taskLabels";
import { StackDetail } from "./StackDetail";

export function Tasks({ id }: { id: string }) {
  const [tasks, setTasks] = useState<Task[]>();
  const [busy, setBusy] = useState(false);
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
  const valid = actionableScans(tasks ?? []);
  async function act(action: string) {
    setBusy(true);
    try {
      setError("");
      await api.manageTask({ action, id, ids: [] });
    } catch {
      setError("任务状态已变化或连接中断，本次操作未完成。");
    } finally {
      setBusy(false);
    }
  }
  return (
    <>
      {offline && (
        <Notice kind="warning">无法获取最新状态，正在重连。请检查配置及数据库连接。</Notice>
      )}

      <section className="panel">
        {tasks ? <StackDetail task={selected} /> : <Notice>正在读取任务详情…</Notice>}
        <Group mt="md">
          <Link to="/">返回概览</Link>
          {selected &&
            valid.includes(selected) &&
            scanActions
              .filter(([, , states]) => states.includes(selected.status))
              .map(([action, label]) => (
                <Button
                  disabled={offline || busy}
                  key={action}
                  variant="light"
                  onClick={() => void act(action)}
                >
                  {label}
                </Button>
              ))}
        </Group>
      </section>
      {error && <Notice kind="error">{error}</Notice>}
    </>
  );
}
