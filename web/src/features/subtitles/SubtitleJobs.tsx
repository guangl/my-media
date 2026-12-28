import { EmptyState } from "../ui/EmptyState";
import type { ActionFeedback } from "../ui/Notice";
import { ActionNotice, Notice } from "../ui/Notice";
import { postJson, readJson } from "../../api/management";
import { Badge, Button, Group, Stack, Text } from "@mantine/core";
import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import type { CatalogItem } from "../../gen/mymedia/v1/system_pb";

type Job = {
  id: string;
  revision: string;
  path: string;
  stale: boolean;
  automatic: boolean;
  review: boolean;
  status: "paused" | "cancelled" | "queued" | "running" | "failed" | "done";
  stage: string;
  attempt: number;
  detail: string;
};
type Report = {
  jobs: Job[];
  inbox: boolean;
  mirror: boolean;
  translation: boolean;
  whisper: boolean;
};
const labels = {
  paused: "已暂停",
  cancelled: "已取消",
  queued: "等待空闲",
  running: "处理中",
  failed: "失败",
  done: "已完成",
};

export function CaptionEvidence({ library, item }: { library: string; item: CatalogItem }) {
  const query = useQuery<Report>({
    queryKey: ["captionEvidence", library, item.id, item.revision],
    queryFn: async ({ signal }) => {
      return readJson<Report>("/manage/subtitles/" + library + "?item=" + item.id, { signal });
    },
    refetchInterval: (q) =>
      ["running", "queued"].includes(q.state.data?.jobs[0]?.status ?? "") ? 4000 : false,
  });
  const job = query.data?.jobs[0];
  if (query.isError)
    return (
      <Notice kind="error" action={{ label: "重试", onClick: () => void query.refetch() }}>
        无法读取画面核查结果
      </Notice>
    );
  if (
    !job?.review ||
    job.status !== "done" ||
    job.stale ||
    (item.chineseSubtitles === "hard" && !job.automatic)
  )
    return null;
  const times = Array.from(job.detail.matchAll(/(\d+(?:\.\d+)?) 秒/g), ([, raw]) => {
    const seconds = Math.round(Number(raw));
    const parts = [Math.floor(seconds / 60) % 60, seconds % 60];
    if (seconds >= 3600) parts.unshift(Math.floor(seconds / 3600));
    return parts.map((n) => String(n).padStart(2, "0")).join(":");
  });
  if (times.length)
    return (
      <div className="captionEvidence">
        {job.automatic ? "自动识别到中文硬字幕" : "自动检测完成，未识别到足够的中文对白"}
        <div>
          {times.map((time, index) => (
            <span key={index}>{time}</span>
          ))}
        </div>
      </div>
    );
  return job.detail ? <p className="captionEvidence">{job.detail}</p> : null;
}

export function SubtitleJobs({
  library,
  work,
  season,
  selection,
}: {
  library: string;
  work?: CatalogItem;
  season: string;
  selection: CatalogItem[];
}) {
  const [busy, wait] = useState(false);
  const [message, setMessage] = useState<ActionFeedback>();
  const scope = work ? (season ? "本季" : "本作品") : "整库";
  const path =
    "/manage/subtitles/" +
    library +
    (work ? "?" + new URLSearchParams({ work: work.workKey, season }) : "");
  const query = useQuery<Report>({
    queryKey: ["subtitleJobs", path],

    refetchInterval: 3000,
    queryFn: async ({ signal }) => {
      return readJson<Report>(path, { signal });
    },
  });
  const report = query.data;
  async function submit(items: Pick<Job, "id" | "revision">[], all = false, review = false) {
    if (busy) return;
    wait(true);
    setMessage(undefined);
    try {
      const response = await postJson(path, {
        all,
        review,
        items: items.map(({ id, revision }) => ({ id, revision })),
      });
      if (!response.ok) {
        setMessage({ ok: false, text: (await response.text()) || "提交失败，请重试。" });
        return;
      }
      const result = (await response.json()) as { queued: number };
      setMessage({
        ok: true,
        text: review
          ? `已加入 ${result.queued} 个画面核查任务。`
          : `已加入 ${result.queued} 个任务。已排队、版本变化或未确认缺中文的文件会跳过。`,
      });
      await query.refetch();
    } catch {
      setMessage({ ok: false, text: "提交失败，请检查连接。" });
    } finally {
      wait(false);
    }
  }
  return (
    <>
      <section className="inlineTools">
        <Stack gap="sm">
          <h3>
            {work
              ? work.title +
                " · " +
                (season === "0" ? "特别篇" : season ? "第 " + season + " 季" : "全部季")
              : "中文字幕补全"}
          </h3>
          <p>
            只处理确认缺中文的影片，保留原字幕。已配置的镜像会收到文件名，翻译服务会收到字幕或转写文本。
          </p>
          {query.isError && (
            <Notice kind="error" action={{ label: "重试", onClick: () => void query.refetch() }}>
              无法读取字幕任务
            </Notice>
          )}
          {report && (
            <>
              <details>
                <summary>字幕来源与服务</summary>
                <Group gap="xs">
                  {(
                    [
                      ["inbox", "收件目录"],
                      ["mirror", "字幕镜像"],
                      ["translation", "翻译"],
                      ["whisper", "转写模型"],
                    ] as const
                  ).map(([key, name]) => (
                    <Badge key={key} variant="light" color={report[key] ? "cyan" : "gray"}>
                      {name} · {report[key] ? "已配置" : "未配置"}
                    </Badge>
                  ))}
                </Group>
              </details>
              <div className="shelfSources">
                <div>
                  <h4>补全缺失字幕</h4>
                  <Group>
                    {selection.length ? (
                      <Button
                        disabled={busy || selection.length === 0}
                        onClick={() => submit(selection)}
                      >
                        补全所选（{selection.length}）
                      </Button>
                    ) : (
                      <Button variant="default" disabled={busy} onClick={() => submit([], true)}>
                        补全{scope}缺失字幕
                      </Button>
                    )}
                  </Group>
                </div>
                <div>
                  <h4>核查画面中的硬字幕</h4>
                  <Group>
                    {selection.length ? (
                      <Button
                        variant="light"
                        disabled={busy || !selection.length}
                        onClick={() => submit(selection, false, true)}
                      >
                        重新检测所选
                      </Button>
                    ) : (
                      <Button
                        variant="subtle"
                        disabled={busy}
                        onClick={() => submit([], true, true)}
                      >
                        重新检测{scope}未检出项
                      </Button>
                    )}
                  </Group>
                </div>
              </div>
              <ActionNotice result={message} />
              <h4>
                {scope}近期记录 · {report.jobs.length}　{!work && <a href="/tasks">全部任务</a>}
              </h4>
              <div className="recentSubs">
                {!report.jobs.length && <EmptyState>暂无任务</EmptyState>}
                {report.jobs.map((job) => (
                  <Stack key={job.id} gap={4} data-subtitle-item={job.id}>
                    <Text size="sm" fw={600} title={job.path} style={{ overflowWrap: "anywhere" }}>
                      {job.path.split("/").at(-1)}
                    </Text>
                    <Group>
                      <Badge
                        color={
                          job.stale
                            ? "gray"
                            : job.status === "failed"
                              ? "red"
                              : job.status === "done"
                                ? "teal"
                                : "blue"
                        }
                      >
                        {job.stale ? "文件已变化" : labels[job.status]}
                      </Badge>
                      <Text size="sm">
                        {job.stage} {job.attempt > 0 && "· 第 " + job.attempt + " 次"}
                      </Text>
                      {job.status === "failed" && !job.stale && (
                        <Button
                          disabled={busy}
                          size="compact-sm"
                          variant="light"
                          onClick={() => submit([job], false, job.review)}
                        >
                          重试
                        </Button>
                      )}
                    </Group>
                    <Text size="sm" c="dimmed">
                      {job.detail}
                    </Text>
                  </Stack>
                ))}
              </div>
            </>
          )}
        </Stack>
      </section>
    </>
  );
}
