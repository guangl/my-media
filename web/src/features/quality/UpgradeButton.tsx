import { Button, Group, Modal, Stack, Text } from "@mantine/core";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { ArrowUpCircle, History } from "lucide-react";
import { useState } from "react";
import { subscriptionRequest } from "../../api/client";

type Status = {
  current: { height?: number; codec?: string; subtitles?: string };
  restore?: string;
  mapped?: boolean;
  reason?: string;
  job?: { state: string; error?: string };
};

export function UpgradeButton({ itemId }: { itemId: string }) {
  const client = useQueryClient();
  const [opened, setOpened] = useState(false);
  const [confirm, setConfirm] = useState("");
  const key = ["quality", itemId];
  const refresh = async () => {
    await Promise.all([
      client.invalidateQueries({ queryKey: ["subscriptions"] }),
      client.invalidateQueries({ queryKey: key }),
      client.invalidateQueries({ queryKey: ["catalog"] }),
    ]);
  };
  const task = useMutation({
    gcTime: 0,
    mutationFn: () => subscriptionRequest("quality", { itemId, op: "upgrade" }),
    onSuccess: refresh,
  });
  const status = useQuery({
    queryKey: key,
    enabled: opened,
    gcTime: 0,
    retry: false,
    refetchOnWindowFocus: false,
    queryFn: () => subscriptionRequest<Status>("quality", { itemId, op: "status" }),
  });
  const restore = useMutation({
    gcTime: 0,
    mutationFn: (tag: string) => subscriptionRequest("quality", { itemId, op: "restore", tag }),
    onSuccess: async () => {
      setConfirm("");
      task.reset();
      await refresh();
    },
  });
  const info = status.data;
  return (
    <>
      <Button
        variant="light"
        loading={task.isPending}
        disabled={task.isSuccess || restore.isPending}
        leftSection={<ArrowUpCircle size={16} />}
        onClick={() => task.mutate()}
        title="自动选择更优版本，核验后替换并保留观看进度"
      >
        {task.isSuccess ? "已加入下载任务" : "升级画质"}
      </Button>
      <Button variant="subtle" leftSection={<History size={16} />} onClick={() => setOpened(true)}>
        版本与恢复
      </Button>
      {task.error && (
        <Text size="sm" c="red" role="alert">
          {task.error.message}
        </Text>
      )}
      <Modal
        opened={opened}
        title="版本与恢复"
        onClose={() => {
          setOpened(false);
          setConfirm("");
          restore.reset();
        }}
        closeOnClickOutside={!restore.isPending}
        closeOnEscape={!restore.isPending}
        withCloseButton={!restore.isPending}
      >
        <Stack>
          {restore.isSuccess && <Text role="status">已恢复上一版，等待媒体库重新扫描。</Text>}
          {status.error && (
            <Text c="red" role="alert">
              {status.error.message}
            </Text>
          )}
          {info && !restore.isSuccess && (
            <>
              <Text fw={600}>
                {info.current.height}p · {info.current.codec}
              </Text>
              {info.current.subtitles && (
                <Text size="sm">
                  {info.current.subtitles === "无内封字幕"
                    ? info.current.subtitles
                    : `内封字幕 · ${info.current.subtitles.replace(/\b(?:zho|chi|zh|chs|cht)\b/gi, "中文")}`}
                </Text>
              )}
              <Text>{info.job?.error || info.job?.state || info.reason || "暂无升级记录"}</Text>
              {info.mapped && <Text size="sm">已核对跨剪辑对白与字幕，续播位置按场景对应。</Text>}
              {!info.restore && !info.job && (
                <Text c="dimmed" size="sm">
                  当前文件没有可用的上一版。
                </Text>
              )}
              {info.restore &&
                (confirm === info.restore ? (
                  <>
                    <Text>
                      将切回上一版视频和字幕。跨剪辑恢复会重新核对当前续播位置，无法定位时保留当前版本。
                    </Text>
                    <Group>
                      <Button
                        color="orange"
                        loading={restore.isPending}
                        onClick={() => restore.mutate(confirm)}
                      >
                        确认恢复
                      </Button>
                      <Button
                        variant="default"
                        disabled={restore.isPending}
                        onClick={() => setConfirm("")}
                      >
                        取消
                      </Button>
                    </Group>
                  </>
                ) : (
                  <Button variant="light" onClick={() => setConfirm(info.restore ?? "")}>
                    恢复上一版
                  </Button>
                ))}
            </>
          )}
          {restore.error && (
            <Text c="red" role="alert">
              {restore.error.message}
            </Text>
          )}
          <Button
            variant="default"
            loading={status.isFetching}
            disabled={restore.isPending}
            onClick={() => {
              setConfirm("");
              restore.reset();
              void status.refetch();
            }}
          >
            刷新核验结果
          </Button>
        </Stack>
      </Modal>
    </>
  );
}
