import { useQuery } from "@tanstack/react-query";
import { Button } from "@mantine/core";
import { lazy, Suspense } from "react";
import { ListFilter, RefreshCw } from "lucide-react";
import { api, statusOptions } from "../../api/client";
import { readJson } from "../../api/management";
import { describe } from "../common/status";
import { DiagnosticReport } from "./DiagnosticReport";
import { EventLog } from "./EventLog";
import { LibraryPanel } from "./LibraryPanel";
import { Playing } from "./Playing";
import { RecentTasks } from "./RecentTasks";
import { releaseOptions, ReleaseStatus } from "./Release";
import { HealthPanel, StoragePanel } from "./ServerPanels";
import { Summary } from "./Summary";
import type { Report } from "./Summary";
import { Notice } from "../ui/Notice";
import "./overview.css";

const Attention = lazy(() =>
  import("./attention/Attention").then(({ Attention }) => ({ default: Attention })),
);

export function Overview({
  inspecting,
  onInspect,
}: {
  inspecting: boolean;
  onInspect: (open: boolean) => void;
}) {
  const release = useQuery(releaseOptions);
  const state = useQuery(statusOptions);
  const data = state.isError ? undefined : state.data;
  const [db, hint] = describe(data?.database ?? "");
  const enabled = data?.initialized === true;
  const libraries = useQuery({
    queryKey: ["libraries"],
    queryFn: ({ signal }) => api.listLibraries({}, { signal }),
    enabled,
    refetchInterval: 30000,
  });
  const recent = useQuery({
    queryKey: ["recentTasks"],
    queryFn: ({ signal }) => api.listTasks({}, { signal }),
    enabled,
    refetchInterval: 10000,
    staleTime: 0,
  });
  const runtime = useQuery({
    queryKey: ["runtime"],
    enabled,
    refetchInterval: 30000,
    queryFn: async ({ signal }) => {
      return readJson<Report["runtime"]>("/manage/runtime", { signal });
    },
  });
  const stats = runtime.isError ? undefined : runtime.data;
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
        <Notice kind="error">无法连接服务器，请检查网络后重新检测。</Notice>
      ) : state.isPending || !data ? (
        <Notice>正在连接服务器…</Notice>
      ) : (
        <div className="overviewGrid">
          <LibraryPanel
            enabled={enabled}
            hint={hint}
            libraries={libraries.data?.libraries}
            loading={libraries.isPending}
            failed={libraries.isError}
          />
          {enabled && <StoragePanel data={data} disk={stats?.disk} loading={runtime.isPending} />}
          {enabled && (
            <>
              <Playing />
              <RecentTasks
                tasks={recent.data?.tasks}
                failed={recent.isError}
                loading={recent.isPending}
              />
            </>
          )}
          <HealthPanel data={data} database={db} stats={stats} />
        </div>
      )}
      <div className="inspection">
        {enabled && (
          <>
            <details
              className="inventory"
              open={inspecting}
              onToggle={(e) => {
                const open = e.currentTarget.open;
                if (open !== inspecting) onInspect(open);
              }}
            >
              <summary>
                <ListFilter size={20} aria-hidden />
                订阅与任务排查
              </summary>
              {inspecting && (
                <Suspense fallback={<Notice>正在加载排查工具…</Notice>}>
                  <Attention />
                </Suspense>
              )}
            </details>
            <Summary showRelease={!release.data || release.isError} />
            <EventLog />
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
            <Notice kind="warning">暂时无法获取服务端版本信息。</Notice>
          ) : (
            release.data && <ReleaseStatus release={release.data} />
          )}
        </div>
      </footer>
    </main>
  );
}
