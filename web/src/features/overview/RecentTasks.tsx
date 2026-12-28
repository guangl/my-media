import { EmptyState } from "../ui/EmptyState";
import { Link } from "@tanstack/react-router";
import { ChevronRight, ListChecks, ListVideo, ScanLine } from "lucide-react";
import type { Task } from "../../gen/mymedia/v1/system_pb";
import { labels } from "../common/taskLabels";
import { PanelHeader } from "../ui/Panel";
import { Notice } from "../ui/Notice";

export function RecentTasks({
  tasks = [],
  loading,
  failed,
}: {
  tasks?: Task[];
  loading: boolean;
  failed: boolean;
}) {
  return (
    <section className="scans">
      <PanelHeader
        icon={ListChecks}
        title="最近任务"
        actions={
          <Link to="/tasks">
            查看全部
            <ChevronRight aria-hidden size={16} />
          </Link>
        }
      />
      {failed ? (
        <Notice kind="error">无法读取任务，请重新检测。</Notice>
      ) : loading ? (
        <Notice>正在查询…</Notice>
      ) : tasks.length ? (
        tasks.slice(0, 5).map((t) => (
          <Link className="scanRow" key={t.id} to="/tasks" search={{ id: t.id, status: "all" }}>
            <ScanLine size={18} aria-hidden />
            <div>
              <h3>{t.library}</h3>
              <p>
                {t.files} 个文件 ·{" "}
                {new Date(t.updated).toLocaleString("zh-CN", {
                  month: "numeric",
                  day: "numeric",
                  hour: "2-digit",
                  minute: "2-digit",
                })}
              </p>
            </div>
            <b className={t.status === "completed" ? "ok" : t.status === "failed" ? "warn" : ""}>
              {labels[t.status] ?? t.status}
            </b>
          </Link>
        ))
      ) : (
        <EmptyState icon={ListVideo}>暂无扫描任务</EmptyState>
      )}
    </section>
  );
}
