import { useRef, useState } from "react";
import {
  Alert,
  Button,
  Divider,
  FileButton,
  Group,
  Modal,
  NumberInput,
  Paper,
  PasswordInput,
  Stack,
  Text,
  Title,
} from "@mantine/core";
import { Archive, Clock, Download, Rss, Upload } from "lucide-react";
import type { LucideIcon } from "lucide-react";
import { useMutation, useQuery } from "@tanstack/react-query";
import { subscriptionRequest } from "../../api/client";
import { subscriptionOptions } from "./queries";
import { labels } from "./model";
import type { Snapshot } from "./model";

type Props = {
  data: Snapshot;
  busy: boolean;
  run: (action: string, body: unknown) => Promise<void>;
};

function Heading({ icon: Icon, children }: { icon: LucideIcon; children: string }) {
  return (
    <Group gap="xs">
      <Icon size={20} color="var(--accent)" aria-hidden />
      <Title order={3} size="h5">
        {children}
      </Title>
    </Group>
  );
}

export function SubscriptionSettings() {
  const query = useQuery({
    ...subscriptionOptions,
    staleTime: 0,
  });
  const change = useMutation({
    gcTime: 0,
    mutationFn: ({ action, body }: { action: string; body: unknown }) =>
      subscriptionRequest(action, body),
    onSuccess: async () => {
      await query.refetch();
    },
  });
  return (
    <Paper component="section" id="subscriptions" className="panel" withBorder>
      <div className="panelHead">
        <h2>订阅</h2>
      </div>
      <Stack gap="md">
        {query.isError && (
          <Group>
            <Text size="sm">{query.error.message}</Text>
            <Button variant="default" onClick={() => void query.refetch()}>
              重新连接
            </Button>
          </Group>
        )}
        {query.isPending && <Text size="sm">正在读取订阅设置…</Text>}
        {change.error && <Alert color="red">{change.error.message}</Alert>}
        {query.data && (
          <SettingsForm
            data={query.data}
            busy={change.isPending}
            run={async (action, body) => {
              await change.mutateAsync({ action, body });
            }}
          />
        )}
      </Stack>
    </Paper>
  );
}

function SettingsForm({ data, run, busy }: Props) {
  const [draft, setMinutes] = useState<number | string>();
  const minutes = draft ?? data.interval;
  const [start, setStart] = useState(false);
  const [error, setError] = useState("");
  const reset = useRef<() => void>(null);
  function send(action: string, body: unknown) {
    void run(action, body).catch(() => undefined);
  }
  async function importFile(file: File | null) {
    if (!file) return;
    setError("");
    try {
      const rows = JSON.parse(await file.text());
      if (!Array.isArray(rows)) throw new Error();
      send("import", { rows });
    } catch {
      setError("无法读取订阅文件，请选择有效的 JSON 备份。");
    } finally {
      reset.current?.();
    }
  }
  function exportFile() {
    const link = document.createElement("a");
    link.href = URL.createObjectURL(
      new Blob([JSON.stringify(Object.values(data.shows))], { type: "application/json" }),
    );
    link.download = "subscriptions.json";
    link.click();
    setTimeout(() => URL.revokeObjectURL(link.href), 1000);
  }
  return (
    <>
      <Stack gap="lg">
        <Stack gap="xs">
          <Heading icon={Clock}>检查间隔</Heading>
          <Text size="sm" c="var(--muted)">
            每 {data.interval} 分钟检查一次{data.kinds.map((k) => labels[k]).join("、")}更新。
            {data.preview ? "验收模式下仅模拟匹配。" : ""}
          </Text>
          <Group gap="xs">
            <NumberInput
              aria-label="检查间隔（分钟）"
              min={1}
              max={1440}
              allowDecimal={false}
              allowNegative={false}
              suffix=" 分钟"
              w={152}
              value={minutes}
              onChange={setMinutes}
            />
            <Button
              disabled={
                busy ||
                typeof minutes !== "number" ||
                minutes < 1 ||
                minutes > 1440 ||
                minutes === data.interval
              }
              onClick={() =>
                void run("interval", { minutes })
                  .then(() => setMinutes(undefined))
                  .catch(() => undefined)
              }
            >
              保存
            </Button>
            {!data.preview && (
              <Button
                variant="default"
                disabled={busy}
                onClick={() => (data.live ? send("pause", {}) : setStart(true))}
              >
                {data.live ? "暂停调度" : "启动调度"}
              </Button>
            )}
          </Group>
        </Stack>
        {data.anibt && (
          <>
            <Divider />
            <PersonalFeed info={data.anibt} busy={busy} run={run} />
          </>
        )}
        <Divider />
        <Stack gap="xs">
          <Heading icon={Archive}>订阅备份</Heading>
          <Text size="sm" c="var(--muted)">
            支持 ANI-RSS 的 ani.v2.json 和片屿订阅备份。
            {data.people && "导出仅包含作品订阅，不含人物订阅规则。"}
            {data.items.some((item) => item.kind === "av") &&
              "导出的文件包含 AV 番号，请妥善保管。"}
          </Text>
          <Group gap="xs">
            <FileButton resetRef={reset} onChange={importFile} accept=".json,application/json">
              {(props) => (
                <Button
                  {...props}
                  disabled={busy}
                  variant="default"
                  leftSection={<Upload size={16} />}
                >
                  导入订阅
                </Button>
              )}
            </FileButton>
            <Button variant="default" leftSection={<Download size={16} />} onClick={exportFile}>
              导出订阅
            </Button>
          </Group>
          {error && <Alert color="red">{error}</Alert>}
        </Stack>
      </Stack>
      <Modal centered opened={start} onClose={() => setStart(false)} title="启动调度">
        <Stack>
          <Text>请确认原调度器已停用。启动后将自动下载匹配的资源。</Text>
          <Group justify="end">
            <Button variant="default" onClick={() => setStart(false)}>
              取消
            </Button>
            <Button
              onClick={() => {
                setStart(false);
                send("start", { stopped: true });
              }}
            >
              启动调度
            </Button>
          </Group>
        </Stack>
      </Modal>
    </>
  );
}

function PersonalFeed({
  info,
  busy,
  run,
}: {
  info: NonNullable<Snapshot["anibt"]>;
  busy: boolean;
  run: (action: string, body: unknown) => Promise<void>;
}) {
  const [link, setLink] = useState("");
  const connected = info.connected;
  return (
    <Stack gap="xs">
      <Heading icon={Rss}>AniBT 个人订阅</Heading>
      <Text size="sm" c="var(--muted)">
        {connected
          ? "断开后会暂停从 AniBT 导入的作品，保留已入库文件。"
          : "从 AniBT「我的订阅」复制个人 RSS 链接，同步最近发布的番剧。"}
      </Text>
      {connected && (
        <Text size="sm">
          {info.at
            ? new Date(info.at * 1000).toLocaleString("zh-CN") +
              " · 匹配 " +
              info.matched +
              " 部 · 新增 " +
              info.added +
              " 部" +
              (info.skipped ? " · 跳过 " + info.skipped + " 条" : "")
            : "已连接"}
        </Text>
      )}
      {info.error && <Alert color="red">{info.error}</Alert>}
      <form
        onSubmit={(event) => {
          event.preventDefault();
          const value = link.trim();
          setLink("");
          void run("anibt", value ? { link: value } : {}).catch(() => undefined);
        }}
      >
        <Group gap="xs">
          <PasswordInput
            flex={1}
            miw={160}
            aria-label="个人 RSS 链接"
            autoComplete="off"
            placeholder={connected ? "粘贴新链接可更换" : "个人 RSS 链接"}
            value={link}
            onChange={(e) => setLink(e.currentTarget.value)}
          />
          <Button type="submit" disabled={busy || (!connected && !link.trim())}>
            {!connected ? "连接并同步" : link.trim() ? "更新并同步" : "立即同步"}
          </Button>
          {connected && (
            <Button
              variant="subtle"
              disabled={busy}
              onClick={() => {
                setLink("");
                void run("anibt", { disconnect: true }).catch(() => undefined);
              }}
            >
              断开
            </Button>
          )}
        </Group>
      </form>
    </Stack>
  );
}
