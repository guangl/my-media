import { Link } from "@tanstack/react-router";
import { memo } from "react";
import { Checkbox } from "@mantine/core";
import type { Task } from "../../gen/mymedia/v1/system_pb";
import { labels } from "./taskLabels";

export const TaskRow = memo(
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
