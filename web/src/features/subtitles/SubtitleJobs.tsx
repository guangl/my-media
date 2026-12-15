import { Badge, Button, Drawer, Group, Stack, Text } from "@mantine/core";
import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import type { CatalogItem } from "../../gen/mymedia/v1/system_pb";

type Job = {
  id: string;
  revision: string;
  path: string;
  stale: boolean;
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

export function SubtitleJobs({
  library,
  selection,
}: {
  library: string;
  selection: CatalogItem[];
}) {
  const [opened, open] = useState(false);
  const [busy, wait] = useState(false);
  const [message, setMessage] = useState("");
  const path = "/manage/subtitles/" + library;
  const query = useQuery<Report>({
    queryKey: ["subtitleJobs", library],
    enabled: opened,
    refetchInterval: opened ? 3000 : false,
    queryFn: async ({ signal }) => {
      const response = await fetch(path, { signal });
      if (!response.ok) throw new Error();
      return response.json();
    },
  });
  const report = query.data;
  async function submit(items: Pick<Job, "id" | "revision">[], all = false, review = false) {
    if (
      busy ||
      !window.confirm(
        review
          ? "对待核实影片抽取六帧进行本地文字识别？此操作不改变字幕状态。"
          : "确认处理" +
              (all ? "整库" : items.length + " 个所选文件") +
              "中已核实缺中文的影片？任务可能向已配置的字幕镜像发送文件名，向翻译服务发送字幕或本地转写文本，并在媒体目录新增独立外挂。",
      )
    )
      return;
    wait(true);
    try {
      const response = await fetch(path, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          all,
          review,
          items: items.map(({ id, revision }) => ({ id, revision })),
        }),
      });
      if (!response.ok) {
        setMessage(await response.text());
        return;
      }
      const result = (await response.json()) as { queued: number };
      setMessage(
        review
          ? `已加入 ${result.queued} 个画面核查任务。`
          : `已加入 ${result.queued} 个任务。已排队、版本变化或未确认缺中文的文件会跳过。`,
      );
      await query.refetch();
    } catch {
      setMessage("提交失败，请检查连接。");
    } finally {
      wait(false);
    }
  }
  return (
    <>
      <Button
        variant="default"
        onClick={() => {
          open(true);
          setMessage("");
        }}
      >
        字幕补全
      </Button>
      <Drawer
        opened={opened}
        onClose={() => open(false)}
        title="中文字幕补全"
        position="right"
        size="lg"
      >
        <Stack>
          <Text>
            在「编辑所选」内核对画面与轨道，确认缺中文后再补全。仅有硬字幕或待核实的文件会跳过。
          </Text>
          <Text size="sm" c="dimmed">
            优先查找与视频完整文件名匹配的 .zh.srt
            并校时，其次翻译外语字幕，最后在本地转写音轨并翻译。不会覆盖原字幕。
          </Text>
          {query.isError && <Text role="alert">无法读取字幕任务</Text>}
          {report && (
            <>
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
              <Group>
                <Button disabled={busy || selection.length === 0} onClick={() => submit(selection)}>
                  补全所选（{selection.length}）
                </Button>
                <Button variant="default" disabled={busy} onClick={() => submit([], true)}>
                  补全整库缺失字幕
                </Button>
              </Group>
              <Text size="sm" c="dimmed">
                待核实影片可先抽帧检查。日文汉字与片尾名单也可能命中，请按提示的时间核对画面。
              </Text>
              <Group>
                <Button
                  variant="light"
                  disabled={busy || !selection.length}
                  onClick={() => submit(selection, false, true)}
                >
                  抽查所选画面
                </Button>
                <Button variant="subtle" disabled={busy} onClick={() => submit([], true, true)}>
                  抽查整库待核实画面
                </Button>
              </Group>
              <Text role="status">{message}</Text>
              <Text fw={600}>最近的任务（最多 100 条）</Text>
              {!report.jobs.length && <Text c="dimmed">暂无任务</Text>}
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
            </>
          )}
        </Stack>
      </Drawer>
    </>
  );
}
