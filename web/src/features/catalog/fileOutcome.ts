type RecordStatus = {
  id: string;
  status: "running" | "done" | "stopped" | "interrupted";
  count: number;
};

export function fileOutcome(token: string, history: RecordStatus[]) {
  const entry = history.find((job) => job.id === token);
  if (!entry) {
    return "无法确认本次操作结果。请刷新近期操作并核对磁盘上的文件，切勿直接重试。";
  }
  switch (entry.status) {
    case "done":
      return "近期操作显示本次已完成，共处理 " + entry.count + " 个文件，无需重试。";
    case "running":
      return "本次操作仍在执行，请稍后刷新近期操作，勿重复提交。";
    case "stopped":
    case "interrupted":
      return (
        "本次操作已停止，记录显示已处理 " +
        entry.count +
        " 个文件。请逐项核对磁盘上的文件后再重新预览。"
      );
  }
}
