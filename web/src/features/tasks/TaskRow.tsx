import { Link } from "@tanstack/react-router";
import { memo } from "react";
import { Checkbox } from "@mantine/core";
import type { Task } from "../../gen/mymedia/v1/system_pb";
import { labels } from "../common/taskLabels";
import { triggers } from "./taskLabels";

export const TaskRow = memo(function TaskRow({
  task,
  status,
  selectable,
  checked,
  toggle,
}: {
  task: Task;
  status: string;
  selectable: boolean;
  checked: boolean;
  toggle: (id: string) => void;
}) {
  return (
    <div className="line">
      {selectable ? (
        <Checkbox
          aria-label={"选择 " + task.library}
          checked={checked}
          onChange={() => toggle(task.id)}
        />
      ) : (
        <span style={{ width: 21 }} />
      )}
      <div style={{ flex: 1 }}>
        <Link to="/tasks" search={{ status, id: task.id }}>
          {task.library}
        </Link>
        <p>
          {triggers[task.trigger] ?? task.trigger} · 更新于{" "}
          {new Date(task.updated.replace(" ", "T").replace(/([+-]\d{2})$/, "$1:00")).toLocaleString(
            "zh-CN",
          )}{" "}
          · 已执行 {task.attempts} 次
          {(task.files > 0 || task.status === "completed") && " · 视频文件 " + task.files}
        </p>
        {task.reason && <p className="warn">{task.reason}</p>}
      </div>
      <b className={task.status === "failed" ? "warn" : task.status === "completed" ? "ok" : ""}>
        {labels[task.status]}
      </b>
    </div>
  );
});
