import { Button } from "@mantine/core";
import { useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { ChevronRight, RefreshCw, ScrollText } from "lucide-react";
import { readJson } from "../../../api/management";
import { subscriptionOptions } from "../../subscriptions/queries";
import type { Snapshot } from "../../tasks/queue";
import { Notice } from "../../ui/Notice";
import { queueSummary, subscriptionSummary } from "./model";
import "./attention.css";

function Count({ value, warn }: { value: number; warn: boolean }) {
  return (
    <>
      <strong className={warn && value ? "warn" : undefined}>
        {value.toLocaleString("zh-CN")}
      </strong>
      <ChevronRight size={16} aria-hidden />
    </>
  );
}

export function Attention() {
  const subscriptions = useQuery({
    ...subscriptionOptions,
    select: subscriptionSummary,
    refetchInterval: 30000,
  });
  const background = useQuery({
    queryKey: ["background-jobs", "attention"],
    queryFn: async ({ signal }) => {
      const data = await readJson<Snapshot>("/manage/background?bucket=attention", {
        cache: "no-store",
        signal,
      });
      return queueSummary(data.recent);
    },
    gcTime: 0,
    refetchInterval: 30000,
  });
  const data = subscriptions.data;
  return (
    <div role="region" aria-label="订阅与任务排查">
      <div className="attentionColumns">
        <div>
          <h3>订阅与下载</h3>
          {subscriptions.isError ? (
            <Notice kind="error">无法读取订阅，请检查订阅服务。</Notice>
          ) : data ? (
            <>
              <p>
                {data.schedule} · {data.downloader}
              </p>
              <div className="attentionRows">
                <Link to="/subscriptions" search={{ focus: "attention" }}>
                  需要关注的作品
                  <Count value={data.attention} warn />
                </Link>
                {data.downloads.map(({ group, count }) => (
                  <Link key={group} to="/tasks" search={{ page: "downloads", id: "", group }}>
                    {group === "历史失败" ? "画质升级历史失败" : "下载 · " + group}
                    <Count value={count} warn={group === "异常"} />
                  </Link>
                ))}
              </div>
              <p>作品与下载任务可能重叠。历史失败包含后续已成功的记录。</p>
            </>
          ) : (
            <Notice>正在读取订阅与下载…</Notice>
          )}
        </div>
        <div>
          <h3>后台任务</h3>
          {background.isError ? (
            <Notice kind="error">无法读取后台任务，请稍后重试。</Notice>
          ) : background.data ? (
            <>
              <p>“需要处理”包含失败、中断等状态。</p>
              <div className="attentionRows">
                {background.data.map(({ kind, name, count }) => (
                  <Link key={kind} to="/tasks" search={{ id: "", kind, focus: "attention" }}>
                    {name}
                    <Count value={count} warn />
                  </Link>
                ))}
              </div>
            </>
          ) : (
            <Notice>正在读取后台任务…</Notice>
          )}
        </div>
      </div>
      <div className="attentionTools">
        <Link to="/tasks" search={{ page: "events", id: "" }}>
          <ScrollText size={17} aria-hidden />
          查看订阅运行记录
        </Link>
        <Button
          variant="default"
          size="sm"
          loading={subscriptions.isFetching || background.isFetching}
          leftSection={<RefreshCw size={16} aria-hidden />}
          onClick={() => {
            void subscriptions.refetch();
            void background.refetch();
          }}
        >
          刷新排查结果
        </Button>
      </div>
    </div>
  );
}
