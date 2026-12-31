import { Link } from "@tanstack/react-router";
import { isEpisodic, localOnly } from "../libraries/options";
import { readJson } from "../../api/management";
import { names } from "./eventLabels";
import { ReleaseStatus } from "./Release";
import type { Release } from "./Release";
import { ChartNoAxesCombined } from "lucide-react";
import { useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { Notice } from "../ui/Notice";

export type Report = {
  release?: Release;
  runtime: {
    schema: number;
    started: string;
    uptime: number;
    cpuSeconds: number;
    residentBytes?: number | null;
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
export function Summary({ showRelease }: { showRelease: boolean }) {
  const [opened, setOpened] = useState(false);
  const data = useQuery({
    queryKey: ["summary"],
    enabled: opened,
    refetchInterval: opened ? 30000 : false,
    queryFn: async ({ signal }) => {
      return readJson<Report>("/manage/summary", { signal });
    },
  });
  const r = data.data?.runtime;
  return (
    <details className="inventory" onToggle={(e) => setOpened(e.currentTarget.open)}>
      <summary>
        <ChartNoAxesCombined aria-hidden size={20} />
        运行统计与数据库升级记录
      </summary>
      {data.isError ? (
        <Notice kind="error">暂时无法获取运行统计。</Notice>
      ) : data.data && r ? (
        <>
          {showRelease && data.data.release && (
            <article>
              <ReleaseStatus release={data.data.release} />
            </article>
          )}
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
            服务累计 CPU {r.cpuSeconds.toFixed(1)} 秒　
            {r.residentBytes != null && (
              <>当前内存 {(r.residentBytes / 1048576).toFixed(1)} MiB　</>
            )}
            峰值内存 {(r.peakBytes / 1048576).toFixed(1)} MiB　缓存{" "}
            {(r.cacheBytes / 1048576).toFixed(1)} MiB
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
          <p>已配置服务　{data.data.providers.join("、") || "未配置"}</p>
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
                　HDR {lib.hdr || 0}　未匹配资料 {lib.unmatched || 0}
              </p>
              <p>
                {lib.no_chinese > 0 && !localOnly(lib.kind) ? (
                  <Link to="/catalog" search={{ library: lib.id, files: "1", review: "captions" }}>
                    缺中文字幕 {lib.no_chinese} 个文件
                  </Link>
                ) : (
                  <>缺中文字幕 {lib.no_chinese || 0} 个文件</>
                )}
                {isEpisodic(lib.kind) && (
                  <>
                    　
                    {lib.gaps > 0 ? (
                      <Link to="/catalog" search={{ library: lib.id, review: "gaps" }}>
                        缺 {lib.gaps} 集
                      </Link>
                    ) : (
                      "缺 0 集"
                    )}
                  </>
                )}
              </p>
              <p>
                最近 24 小时新增 {lib.recent || 0}　离线目录 {lib.offline}　不可用{" "}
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
          <a href="/manage/summary" download="片屿-诊断.json">
            导出诊断摘要
          </a>
        </>
      ) : (
        <Notice>正在统计…</Notice>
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
