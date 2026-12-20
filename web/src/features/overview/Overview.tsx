import { LibraryArtwork } from "../setup/LibraryArtwork";
import { Events } from "./Events";
import { Playing } from "./Playing";
import type { Report } from "./Summary";
import { DiagnosticReport } from "./DiagnosticReport";
import { releaseOptions, ReleaseStatus } from "./Release";
import { Summary } from "./Summary";
import { Link } from "@tanstack/react-router";
import { useQuery } from "@tanstack/react-query";
import { Button } from "@mantine/core";
import {
  ArrowUpRight,
  ChevronRight,
  RefreshCw,
  Server,
  HardDrive,
  Plus,
  ScanLine,
  LibraryBig,
  ListChecks,
  ListVideo,
  TriangleAlert,
} from "lucide-react";
import { describe, diskUsage, capacity } from "./status";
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
    refetchInterval: 30000,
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
  const runtime = useQuery({
    queryKey: ["runtime"],
    enabled,
    refetchInterval: 30000,
    queryFn: async ({ signal }) => {
      const res = await fetch("/manage/runtime", { signal });
      if (!res.ok) throw new Error();
      return (await res.json()) as Report["runtime"];
    },
  });
  const stats = runtime.isError ? undefined : runtime.data;
  const disk = diskUsage(stats?.disk);
  const unavailable = libs.filter((l) => l.unavailable.length);
  return (
    <main className="overview">
      <div className="heading">
        <h1>服务概览</h1>
        <div className="refresh">
          {data && (
            <time>
              更新于 {new Date(state.dataUpdatedAt).toLocaleTimeString("zh-CN", { hour12: false })}
            </time>
          )}
          <Button
            variant="default"
            leftSection={<RefreshCw size={16} aria-hidden />}
            loading={
              state.isFetching || runtime.isFetching || libraries.isFetching || recent.isFetching
            }
            onClick={() => {
              void state.refetch();
              void release.refetch();
              if (enabled) {
                void libraries.refetch();
                void recent.refetch();
                void runtime.refetch();
              }
            }}
          >
            重新检测
          </Button>
        </div>
      </div>
      {state.isError ? (
        <p role="alert" className="warn">
          无法连接服务器，请检查网络后重新检测。
        </p>
      ) : state.isPending ? (
        <p role="status">正在连接服务器…</p>
      ) : (
        <div className="overviewGrid">
          <div className="libraryFocus">
            {enabled && libraries.isPending ? (
              <p role="status">正在读取媒体库…</p>
            ) : enabled && libraries.isError ? (
              <p role="alert" className="warn">
                读取媒体库失败，请重新检测。
              </p>
            ) : enabled && libs.length ? (
              <>
                <div className="panelHead">
                  <h2>
                    <LibraryBig aria-hidden />
                    我的媒体库
                  </h2>
                  <Link to="/setup">
                    管理媒体库
                    <ChevronRight aria-hidden size={16} />
                  </Link>
                </div>
                {unavailable.length > 0 && (
                  <Link className="warn pathAlert" to="/setup">
                    <TriangleAlert size={18} aria-hidden />
                    {unavailable.map((l) => l.name).join("、")} 有目录不可用，检查路径
                  </Link>
                )}
                <div className="shelves">
                  {libs.map((l) => (
                    <Link key={l.id} className="cover" to="/catalog" search={{ library: l.id }}>
                      <LibraryArtwork lib={l} />
                      <ArrowUpRight aria-hidden size={20} />
                      <span>
                        {l.name}
                        <small>
                          {l.unavailable.length ? "目录不可用" : l.roots.length + " 个目录"}
                        </small>
                      </span>
                    </Link>
                  ))}
                </div>
              </>
            ) : (
              <section className="welcome">
                <div className="posterStack" aria-hidden="true">
                  <img src="/art/series.svg" alt="" />
                  <img src="/art/movie.svg" alt="" />
                  <img src="/art/anime.svg" alt="" />
                </div>
                <h2>{enabled ? "添加第一个媒体库" : "设置你的媒体服务器"}</h2>
                <p>{enabled ? "选择媒体目录，自动扫描影片并整理资料。" : hint}</p>
                <Link to="/setup" hash={enabled ? "new-library" : undefined}>
                  <Plus size={19} aria-hidden />
                  {enabled ? "添加媒体库" : "开始配置"}
                </Link>
              </section>
            )}
          </div>
          {enabled && (
            <section className="volume">
              <div className="panelHead">
                <h2>
                  <HardDrive aria-hidden />
                  存储空间
                </h2>
                <small>数据盘</small>
              </div>
              {disk ? (
                <div className="usage">
                  <div className="dial">
                    <svg viewBox="0 0 112 112" aria-hidden="true">
                      <circle cx="56" cy="56" r="49" />
                      <circle
                        cx="56"
                        cy="56"
                        r="49"
                        pathLength="100"
                        strokeDasharray={disk.percent + " 100"}
                        stroke={disk.percent >= 90 ? "var(--amber)" : "var(--accent)"}
                      />
                    </svg>
                    <strong>{disk.percent}%</strong>
                    <small>已用</small>
                  </div>
                  <dl>
                    <div>
                      <dt>已用</dt>
                      <dd>{disk.used}</dd>
                    </div>
                    <div>
                      <dt>可用</dt>
                      <dd>{disk.free}</dd>
                    </div>
                    <div>
                      <dt>总计</dt>
                      <dd>{disk.total}</dd>
                    </div>
                  </dl>
                </div>
              ) : (
                <p>{runtime.isPending ? "正在读取容量…" : "暂时无法读取磁盘容量"}</p>
              )}
              {data && (
                <div className="cache">
                  <small>派生缓存</small>
                  <span>
                    {capacity(data.cacheMib * 2 ** 20)} / {data.cacheGib} GiB
                  </span>
                  <progress
                    aria-label="缓存使用量"
                    max={data.cacheGib * 1024}
                    value={data.cacheMib}
                  />
                </div>
              )}
            </section>
          )}
          {enabled && (
            <>
              <Playing />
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
                {recent.isError ? (
                  <p className="warn">无法读取任务，请重新检测。</p>
                ) : recent.isPending ? (
                  <p>正在查询…</p>
                ) : tasks.length ? (
                  tasks.map((t) => (
                    <Link
                      className="scanRow"
                      key={t.id}
                      to="/tasks"
                      search={{ id: t.id, status: "all" }}
                    >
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
                      <b
                        className={
                          t.status === "completed" ? "ok" : t.status === "failed" ? "warn" : ""
                        }
                      >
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
            </>
          )}
          <section className="health">
            <div className="panelHead">
              <h2>
                <Server aria-hidden />
                服务器状态
              </h2>
              <b className="ok">运行中</b>
            </div>
            <dl>
              <div>
                <dt>服务地址</dt>
                <dd>{location.host}</dd>
              </div>
              <div>
                <dt>PostgreSQL</dt>
                <dd className={data?.database === "connected" ? "ok" : "warn"}>{db}</dd>
              </div>
              {stats && (
                <div>
                  <dt>当前内存</dt>
                  <dd>{stats.residentBytes == null ? "未知" : capacity(stats.residentBytes)}</dd>
                </div>
              )}
              {data && enabled && (
                <div>
                  <dt>可用请求名额</dt>
                  <dd>
                    前台 {data.foregroundSlots} · 后台约 {data.backgroundSlots}
                  </dd>
                </div>
              )}
            </dl>
          </section>
        </div>
      )}
      <div className="inspection">
        {enabled && (
          <>
            <Summary showRelease={!release.data || release.isError} />
            <Events />
          </>
        )}
        <DiagnosticReport />
      </div>
      <footer>
        <div>
          {data?.hardware}　{data?.diagnostics}
        </div>
        <div>
          {release.isError ? (
            <span className="warn">暂时无法获取服务端版本信息。</span>
          ) : (
            release.data && <ReleaseStatus release={release.data} />
          )}
        </div>
      </footer>
    </main>
  );
}
