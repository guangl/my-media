import { Link } from "@tanstack/react-router";
import { ChevronRight, ListChecks, ListVideo, ScanLine } from "lucide-react";
import type { Task } from "../../gen/mymedia/v1/system_pb";
import { labels } from "../common/taskLabels";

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
      <div className="panelHead">
        <h2>
          <ListChecks aria-hidden />
          最近任务
        </h2>
        <Link to="/tasks">
          查看全部
          <ChevronRight aria-hidden size={16} />
        </Link>
      </div>
      {failed ? (
        <p className="warn">无法读取任务，请重新检测。</p>
      ) : loading ? (
        <p>正在查询…</p>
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
        <div className="idle">
          <ListVideo aria-hidden />
          <p>暂无扫描任务</p>
        </div>
      )}
    </section>
  );
}
