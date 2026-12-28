import { getResponse, postJson } from "../../api/management";
import { Stethoscope } from "lucide-react";
import { useState } from "react";
import { Button, Group } from "@mantine/core";
import { compatibility, releaseOptions } from "./Release";
import { describe } from "../common/status";
import { Notice } from "../ui/Notice";

type Report = {
  generated: string;
  version: string;
  database: string;
  databaseMs: number;
  clientMs: number;
  directories?: string[] | null;
  services?: { provider: string; ok: boolean; timedOut?: boolean; ms: number }[] | null;
  summary?: { release?: { api?: number } } | null;
  clientApi: ReturnType<typeof compatibility>;
  logs?: unknown;
};

export function DiagnosticReport() {
  const [report, setReport] = useState<Report>();
  const [pending, setPending] = useState(false);
  const [error, setError] = useState("");
  async function diagnose() {
    setPending(true);
    setError("");
    setReport(undefined);
    try {
      const start = performance.now();
      const check = await getResponse("/healthz", {
        cache: "no-store",
        signal: AbortSignal.timeout(5000),
      });
      if (!check.ok || (await check.text()) !== "ok") throw new Error();
      const clientMs = Math.round(performance.now() - start);
      const result = await postJson("/manage/diagnostics", null, {
        signal: AbortSignal.timeout(60000),
      });
      if (!result.ok) throw new Error();
      const data = (await result.json()) as Omit<Report, "clientMs" | "clientApi">;
      let serverApi = data.summary?.release?.api;
      if (!serverApi) {
        // The database can be offline even while the server responds to diagnostics.
        const release = await releaseOptions
          .queryFn({ signal: AbortSignal.timeout(5000) })
          .catch(() => null);
        if (release && release.running === data.version) serverApi = release.api;
      }
      setReport({ ...data, clientMs, clientApi: compatibility(serverApi) });
    } catch {
      setError("诊断未完成，请检查连接或稍后重试。");
    } finally {
      setPending(false);
    }
  }
  function download() {
    const a = document.createElement("a");
    const url = URL.createObjectURL(
      new Blob([JSON.stringify(report, null, 2)], { type: "application/json" }),
    );
    a.href = url;
    a.download = "片屿-诊断.json";
    a.click();
    setTimeout(() => URL.revokeObjectURL(url), 30000);
  }
  return (
    <details className="inventory">
      <summary>
        <Stethoscope size={20} aria-hidden />
        连接与目录诊断
      </summary>
      <p>
        检查浏览器连接、数据库、媒体目录权限及已配置的第三方接口。报告包含目录路径与最近 100
        条原始日志，分享前请检查内容。
      </p>
      <Group>
        <Button loading={pending} onClick={diagnose}>
          生成诊断报告
        </Button>
        {report && (
          <Button variant="default" onClick={download}>
            下载报告
          </Button>
        )}
      </Group>
      {error && <Notice kind="error">{error}</Notice>}
      {report && (
        <article aria-live="polite">
          <strong>
            {new Date(report.generated).toLocaleString()} · 浏览器往返 {report.clientMs} ms
          </strong>
          <p>
            数据库 {describe(report.database)[0]} · {report.databaseMs} ms
          </p>
          <p>
            <span className={report.clientApi.compatible ? undefined : "warn"}>
              {report.clientApi.message}
            </span>
          </p>
          {report.database === "connected" && (
            <>
              {!report.directories ? (
                <Notice kind="warning">目录检查失败</Notice>
              ) : report.directories.length === 0 ? (
                <p>尚未添加媒体目录</p>
              ) : (
                report.directories.map((line) => <p key={line}>{line}</p>)
              )}
              {!report.services ? (
                <Notice kind="warning">无法获取外部服务检测结果</Notice>
              ) : report.services.length === 0 ? (
                <p>暂无可测试的外部服务</p>
              ) : (
                report.services.map((item) => (
                  <p key={item.provider} className={item.ok ? "ok" : "warn"}>
                    {item.provider} ·{" "}
                    {item.ok ? "连接成功" : item.timedOut ? "检测超时" : "连接失败"} · {item.ms} ms
                  </p>
                ))
              )}
              {(!report.summary || !report.logs) && (
                <Notice kind="warning">部分运行统计或日志读取失败。</Notice>
              )}
            </>
          )}
        </article>
      )}
    </details>
  );
}
