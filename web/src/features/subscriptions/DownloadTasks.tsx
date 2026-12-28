import { EmptyState } from "../ui/EmptyState";
import { useState } from "react";
import {
  Badge,
  Button,
  Group,
  Modal,
  Paper,
  Progress,
  Stack,
  Text,
  TextInput,
} from "@mantine/core";
import { subscriptionRequest } from "../../api/client";
import { Notice } from "../ui/Notice";
import type { Snapshot } from "./model";

export function DownloadTasks({
  data,
  send,
}: {
  data: Snapshot;
  send: (action: string, body: { tag: string }) => void;
}) {
  const [cancelTag, setCancelTag] = useState<string>();
  const jobs = Object.values(data.jobs).sort((a, b) => b.at - a.at);
  return (
    <>
      <Paper p="md" withBorder>
        <Stack gap="xs">
          <Group gap="xs">
            <Text fw={600}>
              qBittorrent{data.downloader?.connected && " " + data.downloader.version}
            </Text>
            <Badge variant="light" color={data.downloader?.connected ? "teal" : "gray"}>
              {data.downloader?.connected ? "已连接" : data.downloader ? "连接失败" : "未配置"}
            </Badge>
            {data.downloader?.connected && (
              <Text size="sm">
                共 {data.downloader.total} 个任务 · 下载中 {data.downloader.downloading} 个
              </Text>
            )}
          </Group>
          <Text size="sm" c="var(--muted)">
            {data.preview
              ? "验收模式仅查看下载器状态，不会提交或更改任务。"
              : "仅管理由片屿订阅提交的任务。"}
          </Text>
        </Stack>
      </Paper>
      <TorrentDownload />
      {jobs.length ? (
        jobs.map((j) => (
          <Paper withBorder p="md" key={j.tag}>
            <Text>{j.title}</Text>
            <Progress value={100 * j.progress} />
            <Text>
              {j.state} · {Math.round(j.progress * 100)}% · {((j.speed || 0) / 1048576).toFixed(1)}{" "}
              MB/s {j.error || j.path}
            </Text>
            {!["完成", "取消"].includes(j.state) && (
              <Group>
                {[
                  ["stop", "暂停"],
                  ["startTask", "继续"],
                  ["retry", "重试整理"],
                  ["deleteTask", "取消并跳过"],
                ].map(([a, l]) => (
                  <Button
                    key={a}
                    onClick={() => {
                      if (a === "deleteTask") setCancelTag(j.tag);
                      else send(a, { tag: j.tag });
                    }}
                  >
                    {l}
                  </Button>
                ))}
              </Group>
            )}
          </Paper>
        ))
      ) : (
        <EmptyState>暂无片屿订阅任务</EmptyState>
      )}
      <Modal
        opened={!!cancelTag}
        title="取消下载任务"
        centered
        onClose={() => setCancelTag(undefined)}
      >
        <Stack>
          <Text>取消任务并跳过该集？</Text>
          <Group justify="end">
            <Button variant="default" onClick={() => setCancelTag(undefined)}>
              返回
            </Button>
            <Button
              onClick={() => {
                if (cancelTag) send("deleteTask", { tag: cancelTag });
                setCancelTag(undefined);
              }}
            >
              取消并跳过
            </Button>
          </Group>
        </Stack>
      </Modal>
    </>
  );
}

function TorrentDownload() {
  const [source, setSource] = useState("");
  const [pending, setPending] = useState(false);
  const [error, setError] = useState("");
  async function download() {
    setPending(true);
    setError("");
    try {
      const result = await subscriptionRequest<{ name: string; content: string }>("torrent", {
        source: source.trim(),
      });
      const bytes = Uint8Array.from(atob(result.content), (c) => c.charCodeAt(0));
      const link = document.createElement("a");
      link.href = URL.createObjectURL(new Blob([bytes], { type: "application/x-bittorrent" }));
      link.download = result.name;
      link.click();
      setTimeout(() => URL.revokeObjectURL(link.href), 1000);
      setSource("");
    } catch (e) {
      setError(String(e));
    } finally {
      setPending(false);
    }
  }
  return (
    <form
      onSubmit={(event) => {
        event.preventDefault();
        void download();
      }}
    >
      <Stack gap="xs">
        <Text size="sm">
          支持 AniBT 番剧和其他类发布链接、发布编号或磁力链接。仅保存种子文件，磁力转换只向 AniBT
          提交哈希。
        </Text>
        <Group gap="xs">
          <TextInput
            flex={1}
            miw={160}
            aria-label="资源链接"
            placeholder="发布链接、编号或磁力链接"
            autoComplete="off"
            value={source}
            onChange={(event) => setSource(event.currentTarget.value)}
          />
          <Button type="submit" loading={pending} disabled={!source.trim()}>
            下载种子
          </Button>
        </Group>
        {error && <Notice kind="error">{error}</Notice>}
      </Stack>
    </form>
  );
}
