import { Events, names } from "./Events";
import { Playing } from "./Playing";
import { useState } from "react";
import { useQuery } from "@tanstack/react-query";

type Report = {
  release: {
    built: string;
    running: string;
    state: "failed" | "available" | "current" | "disabled";
    tag?: string;
    notes?: string;
    checked?: string;
    api: number;
  };
  runtime: {
    schema: number;
    started: string;
    uptime: number;
    cpuSeconds: number;
    peakBytes: number;
    cacheBytes: number;
    activeScans: number;
    children: number;
    mediaBytes: number;
    disk: { total: number; free: number } | null;
  };
  libraries: {
    id: string;
    name: string;
    files: number;
    duplicates: number;
    kind: string;
    seasons: number;
    episodes: number;
    seconds: number;
    bytes: number;
    works: number;
    problems: number;
    unavailable: number;
    recent: number;
    offline: number;
    gaps: number;
    hdr: number;
    unmatched: number;
    no_chinese: number;
    pixels: Record<string, number> | null;
    codecs: Record<string, number> | null;
  }[];
  upgrades: {
    id: number;
    previous: number;
    target: number;
    started: string;
    finished: string;
    build: string;
  }[];
  providers: string[];
  background: { waiting: number; running: number; failed: number };
  alerts: { id: number; category: string; created: string; message: string }[];
  failedScans: number;
  waiting: number;
  databaseBytes: number;
  latest: { title: string; added_at: string }[];
};
export function Summary() {
  const [opened, setOpened] = useState(false);
  const data = useQuery({
    queryKey: ["summary"],
    enabled: opened,
    refetchInterval: opened ? 30000 : false,
    queryFn: async ({ signal }) => {
      const res = await fetch("/manage/summary", { signal });
      if (!res.ok) throw new Error();
      return (await res.json()) as Report;
    },
  });
  const r = data.data?.runtime;
  return (
    <details className="inventory" onToggle={(e) => setOpened(e.currentTarget.open)}>
      <summary>运行统计与数据库升级记录</summary>
      {data.isError ? (
        <p>暂时无法获取运行统计。</p>
      ) : data.data && r ? (
        <>
          <article>
            <strong>
              服务端 {data.data.release.running} · API v{data.data.release.api}
            </strong>
            <p>
              构建于 {new Date(Number(data.data.release.built) * 1000).toLocaleString()} ·
              客户端需支持 API v{data.data.release.api}
            </p>
            <p>
              {
                {
                  disabled: "未配置更新来源",
                  failed: "更新检查失败，局域网服务可继续使用",
                  available: "发现新版本 " + data.data.release.tag + "，请手动更新镜像",
                  current: "当前已是最新版本",
                }[data.data.release.state]
              }
            </p>
            {data.data.release.checked && (
              <small>检查于 {new Date(data.data.release.checked).toLocaleString()}</small>
            )}
            {data.data.release.notes && (
              <details>
                <summary>更新日志</summary>
                <p style={{ whiteSpace: "pre-wrap" }}>{data.data.release.notes}</p>
              </details>
            )}
          </article>
          {opened && <Playing />}
          {opened && <Events />}
          <p>
            启动于 {new Date(r.started).toLocaleString("zh-CN")}　运行 {Math.floor(r.uptime / 60)}{" "}
            分钟　待扫描 {data.data.waiting}　数据库{" "}
            {(data.data.databaseBytes / 1048576).toFixed(1)} MiB
          </p>
          <p>最近入库　{data.data.latest.map((item) => item.title).join("、") || "暂无"}</p>
          <p>
            近 24 小时失败扫描 {data.data.failedScans} 次　正在扫描 {r.activeScans}　子进程{" "}
            {r.children}
          </p>
          <p>
            服务累计 CPU {r.cpuSeconds.toFixed(1)} 秒　峰值内存 {(r.peakBytes / 1048576).toFixed(1)}{" "}
            MiB　缓存 {(r.cacheBytes / 1048576).toFixed(1)} MiB
          </p>
          <p>
            累计播放传输 {(r.mediaBytes / 1048576).toFixed(1)} MiB　
            {r.disk
              ? "数据盘可用 " +
                (r.disk.free / 1073741824).toFixed(1) +
                " / " +
                (r.disk.total / 1073741824).toFixed(1) +
                " GiB"
              : "暂时无法读取磁盘容量"}
          </p>
          <p>
            第三方服务　{data.data.providers.join("、") || "未配置"}　可在「连接与目录诊断」测试连接
          </p>
          <p>
            后台任务　执行中 {data.data.background.running}　等待 {data.data.background.waiting}　近
            24 小时失败或中断 {data.data.background.failed}
          </p>
          <h3>近 24 小时告警</h3>
          {!data.data.alerts.length && <p>暂无告警</p>}
          {data.data.alerts.map((a) => (
            <p className="warn" key={a.id}>
              {new Date(a.created).toLocaleString()}　{names[a.category] ?? a.category} ·{" "}
              {a.message}
            </p>
          ))}
          <h3>影视库合计</h3>
          <p>
            {Object.entries({
              movie: "电影",
              series: "电视剧",
              anime: "番剧",
              documentary: "纪录片",
            })
              .map(
                ([kind, label]) =>
                  label +
                  " " +
                  data.data?.libraries
                    .filter((lib) => lib.kind === kind)
                    .reduce((n, lib) => n + (lib.works || 0), 0) +
                  " 部",
              )
              .join("　")}
          </p>
          <p>{totals(data.data.libraries)}</p>
          {data.data.libraries.map((lib) => (
            <article key={lib.id}>
              <strong>{lib.name}</strong>　{lib.works || 0} 部 · {lib.seasons || 0} 季 ·{" "}
              {lib.episodes || 0} 集
              <p>
                {lib.files} 个文件 · {(lib.bytes / 1073741824).toFixed(2)} GiB ·{" "}
                {(lib.seconds / 3600).toFixed(1)} 小时　
                {Object.entries(lib.codecs ?? {})
                  .map(([key, n]) => key + " × " + n)
                  .join("　")}
              </p>
              <p>
                {Object.entries(lib.pixels ?? {})
                  .map(([k, v]) => k + " × " + v)
                  .join("　")}
                　HDR {lib.hdr || 0}　缺集 {lib.gaps}　确认缺中文 {lib.no_chinese || 0}
                　未匹配资料 {lib.unmatched || 0}
              </p>
              <p>
                最近 24 小时新增 {lib.recent || 0}　离线目录 {lib.offline}　缺失或待核实{" "}
                {lib.unavailable || 0}　异常 {lib.problems || 0}　已校验重复副本 {lib.duplicates}
              </p>
            </article>
          ))}
          <h3>数据库 v{r.schema}</h3>
          {data.data.upgrades.map((u) => (
            <p key={u.id}>
              {new Date(u.finished).toLocaleString("zh-CN")}　
              {u.previous ? "v" + u.previous : "初始化"} → v{u.target}　服务 {u.build}　
              {new Date(u.finished).getTime() - new Date(u.started).getTime()} ms
            </p>
          ))}
          <a href="/manage/summary" download="MyMedia-诊断.json">
            导出诊断摘要
          </a>
        </>
      ) : (
        <p>正在统计…</p>
      )}
    </details>
  );
}

function totals(rows: Report["libraries"]) {
  const sum = rows
    .filter((row) => ["movie", "series", "anime", "documentary"].includes(row.kind))
    .reduce(
      (t, row) => ({
        seasons: t.seasons + (row.seasons || 0),
        episodes: t.episodes + (row.episodes || 0),
        seconds: t.seconds + (row.seconds || 0),
        bytes: t.bytes + (row.bytes || 0),
        duplicates: t.duplicates + row.duplicates,
      }),
      { seasons: 0, episodes: 0, seconds: 0, bytes: 0, duplicates: 0 },
    );
  return (
    sum.seasons +
    " 季 · " +
    sum.episodes +
    " 集 · " +
    (sum.seconds / 3600).toFixed(1) +
    " 小时 · " +
    (sum.bytes / 1073741824).toFixed(2) +
    " GiB · 已校验重复副本 " +
    sum.duplicates
  );
}
