import { DiagnosticReport } from "./DiagnosticReport";
import { releaseOptions, ReleaseStatus } from "./Release";
import { Summary } from "./Summary";
import { Link } from "@tanstack/react-router";
import { useQuery } from "@tanstack/react-query";
import { Button } from "@mantine/core";
import {
  ArrowUpRight,
  ChevronRight,
  Database,
  RefreshCw,
  Server,
  HardDrive,
  Activity,
  FolderPlus,
  ScanLine,
  Package,
} from "lucide-react";
import { describe } from "./status";
import { api, statusOptions } from "../../api/client";
import { labels } from "../tasks/taskLabels";

export function Overview() {
  const release = useQuery(releaseOptions);
  const state = useQuery(statusOptions);
  const data = state.isError ? undefined : state.data;
  const [db, hint] = describe(data?.database ?? "");
  const enabled = data?.initialized === true;
  const libraries = useQuery({
    queryKey: ["libraries"],
    queryFn: () => api.listLibraries({}),
    enabled,
  });
  const recent = useQuery({
    queryKey: ["recentTasks"],
    queryFn: () => api.listTasks({}),
    enabled,
    refetchInterval: 10000,
    staleTime: 0,
  });
  const libs = libraries.data?.libraries ?? [];
  const tasks = recent.data?.tasks.slice(0, 5) ?? [];
  return (
    <main>
      <div className="heading">
        <h1>控制台</h1>
        <Button
          variant="default"
          leftSection={<RefreshCw size={16} aria-hidden />}
          loading={state.isFetching}
          onClick={() => {
            void state.refetch();
            void release.refetch();
            if (enabled) {
              void libraries.refetch();
              void recent.refetch();
            }
          }}
        >
          重新检测
        </Button>
      </div>
      {enabled && libs.length > 0 ? (
        <>
          <div className="sectionTitle">
            <h2>我的媒体库</h2>
            <Link to="/setup">
              管理媒体库 <ChevronRight aria-hidden size={16} />
            </Link>
          </div>
          <div className="shelves">
            {libs.map((l) => (
              <Link key={l.id} className="cover" to="/catalog" search={{ library: l.id }}>
                <img alt="" src={"/manage/cover/" + l.id} />
                <ArrowUpRight aria-hidden size={20} />
                <span>
                  {l.name}
                  <small>
                    {l.unavailable.length
                      ? "目录不可用"
                      : l.language + "　·　" + l.roots.length + " 个目录"}
                  </small>
                </span>
              </Link>
            ))}
          </div>
        </>
      ) : data && !libraries.isPending && libraries.isError ? (
        <p className="warn">读取媒体库失败，请重新检测。</p>
      ) : (
        data &&
        (!enabled || !libraries.isPending) && (
          <section className="welcome">
            <h2>{enabled ? "添加第一个媒体库" : "设置你的媒体服务器"}</h2>
            <p>{enabled ? "选择媒体目录，开始扫描与识别。" : hint}</p>
            <Link to="/setup">
              <FolderPlus size={19} aria-hidden />
              {enabled ? "添加媒体库" : "开始配置"}
            </Link>
          </section>
        )
      )}
      <div className="dashboard">
        <div>
          <div className="sectionTitle">
            <h2>服务器状态</h2>
          </div>
          <section aria-live="polite">
            <div className="line">
              <Server aria-hidden />
              <div>
                <h3>{data?.serverName || "媒体服务"}</h3>
                <p>{location.host}</p>
              </div>
              <b className={data ? "ok" : "warn"}>
                {data ? "运行中" : state.isPending ? "检测中" : "无法连接"}
              </b>
            </div>
            <div className="line">
              <Database aria-hidden />
              <div>
                <h3>PostgreSQL</h3>
                <p>{data ? hint : "等待连接"}</p>
              </div>
              <b className={data?.database === "connected" ? "ok" : "warn"}>
                {data ? db : "待检测"}
              </b>
            </div>
            {enabled && (
              <>
                <div className="line">
                  <HardDrive aria-hidden />
                  <div>
                    <h3>派生缓存</h3>
                    <p>
                      已用 {data.cacheMib.toFixed(1)} MiB · 上限 {data.cacheGib} GiB
                    </p>
                    <progress
                      aria-label="缓存使用量"
                      max={data.cacheGib * 1024}
                      value={data.cacheMib}
                    />
                  </div>
                </div>
                <div className="line">
                  <Activity aria-hidden />
                  <div>
                    <h3>可用请求名额</h3>
                    <p>
                      前台 {data.foregroundSlots}　·　后台约 {data.backgroundSlots}
                    </p>
                  </div>
                </div>
              </>
            )}
            {release.isError ? (
              <p className="warn">暂时无法获取服务端版本信息。</p>
            ) : (
              release.data && (
                <div className="line">
                  <Package aria-hidden />
                  <div>
                    <ReleaseStatus release={release.data} />
                  </div>
                </div>
              )
            )}
          </section>
        </div>
        {enabled && (
          <div>
            <div className="sectionTitle">
              <h2>最近任务</h2>
              <Link to="/tasks">
                查看全部 <ChevronRight size={16} aria-hidden />
              </Link>
            </div>
            <section>
              {tasks.map((t) => (
                <Link className="line" key={t.id} to="/tasks" search={{ id: t.id, status: "all" }}>
                  <ScanLine aria-hidden />
                  <div>
                    <h3>{t.library}</h3>
                    <p>
                      {t.files} 个文件　·　
                      {new Date(t.updated).toLocaleString("zh-CN", {
                        month: "numeric",
                        day: "numeric",
                        hour: "2-digit",
                        minute: "2-digit",
                      })}
                    </p>
                  </div>
                  <b
                    className={
                      t.status === "completed" ? "ok" : t.status === "failed" ? "warn" : ""
                    }
                  >
                    {labels[t.status]}
                  </b>
                </Link>
              ))}
              {!tasks.length && (
                <div className="line">
                  {recent.isError
                    ? "无法读取任务"
                    : recent.isPending
                      ? "正在查询…"
                      : "暂无扫描任务"}
                </div>
              )}
            </section>
          </div>
        )}
      </div>
      {enabled && <Summary showRelease={!release.data || release.isError} />}
      <DiagnosticReport />
      {data && (
        <footer>
          <span>
            MyMedia v{data.version}　·　{data.hardware}　·　{data.diagnostics}
          </span>
          <span>检测于 {new Date(state.dataUpdatedAt).toLocaleTimeString("zh-CN")}</span>
        </footer>
      )}
    </main>
  );
}
