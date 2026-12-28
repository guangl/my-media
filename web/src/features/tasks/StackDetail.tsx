import { memo } from "react";
import { Link } from "@tanstack/react-router";
import type { Task } from "../../gen/mymedia/v1/system_pb";
import { labels } from "../common/taskLabels";
import { Notice } from "../ui/Notice";
import { triggers } from "./taskLabels";

export const StackDetail = memo(function StackDetail({ task }: { task?: Task }) {
  return task ? (
    <>
      <h2>
        {task.library} · {labels[task.status]}
      </h2>
      <p>已统计 {task.files} 个视频文件</p>
      <p>
        目录 {task.completedRoots} / {task.totalRoots} · {triggers[task.trigger] ?? task.trigger}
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
      <p>
        更新于{" "}
        {new Date(task.updated.replace(" ", "T").replace(/([+-]\d{2})$/, "$1:00")).toLocaleString(
          "zh-CN",
        )}
      </p>
      {task.reason && <Notice kind="warning">{task.reason}</Notice>}
    </>
  ) : (
    <Notice kind="warning">最近任务中未找到此记录。</Notice>
  );
});
