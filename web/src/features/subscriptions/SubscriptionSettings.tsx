import { useRef, useState } from "react";
import {
  Button,
  FileButton,
  Group,
  Modal,
  PasswordInput,
  Select,
  Stack,
  Text,
} from "@mantine/core";
import { Download, Upload } from "lucide-react";
import { useMutation, useQuery } from "@tanstack/react-query";
import { subscriptionRequest } from "../../api/client";
import { Notice } from "../ui/Notice";
import { NumberStepper } from "../ui/NumberStepper";
import { Panel, SettingRow } from "../ui/Panel";
import { subscriptionOptions } from "./queries";
import { labels } from "./model";
import type { Snapshot } from "./model";

type Props = {
  data: Snapshot;
  busy: boolean;
  run: (action: string, body: unknown) => Promise<void>;
};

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
    <Panel id="subscriptions" title="订阅">
      {query.isError && (
        <Notice
          kind="error"
          action={{
            label: "重新连接",
            onClick: () => void query.refetch(),
            disabled: query.isFetching,
          }}
        >
          {query.error.message}
        </Notice>
      )}
      {query.isPending && <Notice>正在读取订阅设置…</Notice>}
      {change.error && <Notice kind="error">{change.error.message}</Notice>}
      {query.data && (
        <SettingsForm
          data={query.data}
          busy={change.isPending}
          run={async (action, body) => {
            await change.mutateAsync({ action, body });
          }}
        />
      )}
    </Panel>
  );
}

function SettingsForm({ data, run, busy }: Props) {
  const [draft, setMinutes] = useState<string>();
  const minutes = Number(draft ?? data.interval);
  const invalid = !Number.isInteger(minutes) || minutes < 1 || minutes > 1440;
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
      <SettingRow
        title="检查间隔"
        description={
          <>
            每 {data.interval} 分钟检查一次{data.kinds.map((k) => labels[k]).join("、")}更新。
            {data.preview ? "验收模式下仅模拟匹配。" : ""}
          </>
        }
      >
        <Group gap={8} justify="flex-end" align="flex-start">
          <NumberStepper
            label="检查间隔（分钟）"
            hideLabel
            min={1}
            max={1440}
            flex="1 1 138px"
            disabled={busy}
            error={invalid && draft !== "" && "请输入 1 至 1440 的整数"}
            value={draft ?? String(data.interval)}
            onChange={setMinutes}
          />
          <Group gap={8} wrap="nowrap">
            <Button
              disabled={busy || invalid || minutes === data.interval}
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
        </Group>
      </SettingRow>
      {data.kinds.includes("av") && data.avSource && (
        <SettingRow
          title="AV 资源来源"
          description="多来源模式先查 JavDB、JavBus，未匹配时依次查询 Torrents.csv、APIBay、Knaben 和 Tokyo Toshokan。BT 索引只接收完整番号，不接收人物姓名。"
        >
          <Select
            aria-label="AV 资源来源"
            allowDeselect={false}
            disabled={busy}
            value={data.avSource}
            data={[
              { value: "multi", label: "多来源自动匹配" },
              { value: "javdb-javbus", label: "仅 JavDB / JavBus" },
              { value: "torrents-csv", label: "仅 Torrents.csv" },
            ]}
            onChange={(value) => {
              if (value && value !== data.avSource) send("interval", { avSource: value });
            }}
          />
        </SettingRow>
      )}
      {data.anibt && <PersonalFeed info={data.anibt} busy={busy} run={run} />}
      <SettingRow
        title="订阅备份"
        description={
          <>
            支持 ANI-RSS 的 ani.v2.json 和片屿订阅备份。
            {data.people && "导出仅包含作品订阅，不含人物订阅规则。"}
            {data.items.some((item) => item.kind === "av") &&
              "导出的文件包含 AV 番号，请妥善保管。"}
          </>
        }
      >
        <Group gap={8} justify="flex-end">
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
        {error && <Notice kind="error">{error}</Notice>}
      </SettingRow>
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
    <SettingRow
      title="AniBT 个人订阅"
      description={
        connected
          ? "断开后会暂停从 AniBT 导入的作品，保留已入库文件。"
          : "从 AniBT「我的订阅」复制个人 RSS 链接，同步最近发布的番剧。"
      }
    >
      <Stack gap={8}>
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
        {info.error && <Notice kind="error">{info.error}</Notice>}
        <form
          onSubmit={(event) => {
            event.preventDefault();
            const value = link.trim();
            setLink("");
            void run("anibt", value ? { link: value } : {}).catch(() => undefined);
          }}
        >
          <Group gap={8} justify="flex-end">
            <PasswordInput
              flex="1 1 160px"
              miw={0}
              aria-label="个人 RSS 链接"
              autoComplete="off"
              placeholder={connected ? "粘贴新链接可更换" : "个人 RSS 链接"}
              value={link}
              onChange={(e) => setLink(e.currentTarget.value)}
            />
            <Group gap={8} wrap="nowrap">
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
          </Group>
        </form>
      </Stack>
    </SettingRow>
  );
}
