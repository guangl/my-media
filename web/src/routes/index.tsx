import { createFileRoute } from "@tanstack/react-router";
import { useQuery } from "@tanstack/react-query";
import { createClient } from "@connectrpc/connect";
import { createConnectTransport } from "@connectrpc/connect-web";
import { Button, Loader } from "@mantine/core";
import { SystemService } from "../gen/mymedia/v1/system_pb";
import { describe } from "../status";

const api = createClient(
  SystemService,
  createConnectTransport({ baseUrl: location.origin, useBinaryFormat: true }),
);
export const Route = createFileRoute("/")({ component: Overview });

function Overview() {
  const state = useQuery({
    queryKey: ["system", location.origin],
    queryFn: ({ signal }) => api.getStatus({}, { signal, timeoutMs: 5000 }),
  });
  const data = state.isError ? undefined : state.data;
  const [db, hint] = describe(data?.database ?? "");
  return (
    <>
      <header>
        <div>
          <strong>
            <svg viewBox="0 0 40 40" aria-hidden="true">
              <rect width="40" height="40" rx="12" fill="#86ebc0" />
              <path fill="#101820" d="M10 10h4v20h-4zm9 0 14 10-14 10z" />
            </svg>
            MyMedia
          </strong>
          <span>管理后台</span>
        </div>
      </header>
      <main>
        <div className="heading">
          <h1>系统概览</h1>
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
        <p>前台可借用空闲的后台名额，两项数值不能相加。</p>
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
