import { createFileRoute } from "@tanstack/react-router";
import { useQuery } from "@tanstack/react-query";
import { Button, Loader } from "@mantine/core";
import { describe } from "../status";

import { Link } from "@tanstack/react-router";
import { statusOptions } from "../api";
export const Route = createFileRoute("/")({ component: Overview });

function Overview() {
  const state = useQuery(statusOptions);
  const data = state.isError ? undefined : state.data;
  const [db, hint] = describe(data?.database ?? "");
  return (
    <>
      <main>
        <div className="heading">
          <h1>{data?.serverName || "系统概览"}</h1>
          <Button
            color="teal"
            variant="light"
            radius="md"
            loading={state.isFetching}
            onClick={() => void state.refetch()}
          >
            重新检测
          </Button>
        </div>
        <section aria-live="polite">
          <div className="line">
            <div>
              <h2>媒体服务</h2>
              <p>ConnectRPC · {location.host}</p>
            </div>
            <b className={data ? "ok" : "warn"}>
              {data ? "运行中" : state.isPending ? <Loader size={14} /> : "无法连接"}
            </b>
          </div>
          <div className="line">
            <div>
              <h2>PostgreSQL</h2>
              <p>{data ? hint : "服务连接成功后检测数据库。"}</p>
            </div>
            <b className={data?.database === "connected" ? "ok" : "warn"}>{data ? db : "待检测"}</b>
          </div>
        </section>
        {data && (
          <div className="line">
            <p>
              {data.hardware} · {data.diagnostics}
              {data.initialized && " · 缓存上限 " + data.cacheGib + " GiB"}
            </p>
            <Link to="/setup">{data.initialized ? "管理媒体库" : "开始配置"} →</Link>
          </div>
        )}
        <h3>请求容量</h3>
        <div className="slots">
          {[
            ["前台可用", data?.foregroundSlots],
            ["后台可用", data?.backgroundSlots],
          ].map(([name, val]) => (
            <article key={name}>
              {name}
              <output>{val ?? "—"}</output>
            </article>
          ))}
        </div>
        <p>后台可用数根据当前进程的扫描任务估算，跨进程上限由数据库控制。</p>
        <footer>
          <span>{data ? "MyMedia v" + data.version : "MyMedia"}</span>
          <span>
            {state.isError
              ? "检测失败，请重试"
              : data
                ? "上次检测　" + new Date(state.dataUpdatedAt).toLocaleTimeString("zh-CN")
                : "检测中"}
          </span>
        </footer>
      </main>
    </>
  );
}
