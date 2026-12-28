import { getResponse } from "../../api/management";
import { z } from "zod/mini";
import { SystemService } from "../../gen/mymedia/v1/system_pb";

const releaseSchema = z.object({
  built: z.string(),
  revision: z.optional(z.string()),
  running: z.string(),
  state: z.enum(["failed", "available", "current", "disabled"]),
  tag: z.optional(z.string()),
  notes: z.optional(z.string()),
  checked: z.optional(z.string()),
  api: z.optional(z.int().check(z.positive())),
});

export type Release = z.infer<typeof releaseSchema>;

export const releaseOptions = {
  queryKey: ["release"],
  refetchInterval: 60000,
  queryFn: async ({ signal }: { signal: AbortSignal }) => {
    const response = await getResponse("/manage/release", {
      cache: "no-store",
      signal: AbortSignal.any([signal, AbortSignal.timeout(5000)]),
    });
    // Older servers may return the SPA fallback. Keep the full inventory on demand.
    if (
      response.status === 404 ||
      (response.ok && response.headers.get("content-type")?.includes("text/html"))
    )
      return null;
    if (!response.ok) throw new Error();
    return releaseSchema.parse(await response.json());
  },
};

export function compatibility(serverApi?: number) {
  const webApi = Number(SystemService.typeName.split(".")[1].slice(1));
  const compatible = serverApi ? serverApi === webApi : null;
  const message =
    compatible === null
      ? "无法确认服务端 API 版本"
      : compatible
        ? `Web 与服务端 API v${webApi} 兼容`
        : `Web API v${webApi} 与服务端 API v${serverApi} 不兼容，请刷新页面或检查镜像版本`;
  return { webApi, serverApi, compatible, message };
}

export function ReleaseStatus({ release }: { release: Release }) {
  const api = compatibility(release.api);
  const states = {
    disabled: "未配置更新来源",
    failed: "更新检查失败，局域网服务可继续使用",
    available: `发现新版本 ${release.tag ?? ""}，请手动更新镜像`,
    current: "当前已是最新版本",
  };
  return (
    <>
      <strong>服务端 {release.running}</strong> · 构建于{" "}
      {new Date(Number(release.built) * 1000).toLocaleString()}
      {release.revision && (
        <span title={release.revision}> · 提交 {release.revision.slice(0, 12)}</span>
      )}
      <p>
        <span className={api.compatible ? undefined : "warn"}>{api.message}</span>
      </p>
      <p>
        <span
          className={
            release.state === "available" || release.state === "failed" ? "warn" : undefined
          }
        >
          {states[release.state]}
        </span>
        {release.checked && <> · 检查于 {new Date(release.checked).toLocaleString()}</>}
      </p>
      {release.notes && (
        <details>
          <summary>更新日志</summary>
          <p style={{ whiteSpace: "pre-wrap", overflowWrap: "anywhere" }}>{release.notes}</p>
        </details>
      )}
    </>
  );
}
