import { getResponse, postJson } from "../../api/management";
import { Button, Checkbox, Group, PasswordInput, Stack, Switch, TextInput } from "@mantine/core";
import { useQuery } from "@tanstack/react-query";
import { Bell, Send } from "lucide-react";
import { useState } from "react";
import { useAction } from "../common/useAction";

type Config = {
  base: string;
  configured: boolean;
  enabled: boolean;
  success: boolean;
  failure: boolean;
  metadataFailure: boolean;
  tag: string;
};
export function Apprise() {
  const query = useQuery({
    queryKey: ["apprise"],
    queryFn: async (): Promise<Config> => {
      const res = await getResponse("/manage/apprise", { cache: "no-store" });
      if (!res.ok) throw new Error(await res.text());
      return res.json();
    },
  });
  return (
    <section className="panel" id="notifications">
      <Stack>
        <h2>
          <Bell size={20} /> 通知管理
        </h2>
        {query.data ? (
          <Preferences initial={query.data} />
        ) : query.isError ? (
          <p role="alert">{query.error.message}</p>
        ) : (
          <p>读取中…</p>
        )}
      </Stack>
    </section>
  );
}
function Preferences({ initial }: { initial: Config }) {
  const [data, set] = useState(initial);
  const [key, setKey] = useState("");
  const { run, busy, feedback } = useAction();
  const ready = !!key.trim() || data.configured;
  function submit(action: string) {
    void run(async () => {
      const { enabled, success, failure, metadataFailure, tag } = data;
      const res = await postJson("/manage/apprise", {
        action,
        key,
        enabled,
        success,
        failure,
        metadataFailure,
        tag,
      });
      if (!res.ok) return await res.text();
      if (action === "test") return "Apprise 已接受测试通知";
      set(await res.json());
      setKey("");
      return action === "save" ? "通知设置已保存" : "已移除通知配置";
    });
  }
  return (
    <fieldset disabled={busy}>
      <Stack>
        <Group justify="space-between">
          <div>
            <strong>Apprise</strong>
            <p>{data.base}</p>
          </div>
          <Switch
            label="启用通知"
            checked={data.enabled}
            onChange={(e) => set({ ...data, enabled: e.target.checked })}
          />
        </Group>
        <div className="pair">
          <PasswordInput
            label="配置密钥"
            autoComplete="new-password"
            placeholder={data.configured ? "已保存，留空沿用" : "Apprise 配置 Key"}
            value={key}
            onChange={(e) => setKey(e.target.value)}
          />
          <TextInput
            label="通知标签（可选）"
            placeholder="留空使用默认接收渠道"
            value={data.tag}
            onChange={(e) => set({ ...data, tag: e.target.value })}
          />
        </div>
        <Group align="flex-start">
          <Checkbox
            label="扫描完成"
            checked={data.success}
            onChange={(e) => set({ ...data, success: e.target.checked })}
          />
          <Checkbox
            label="扫描失败"
            checked={data.failure}
            onChange={(e) => set({ ...data, failure: e.target.checked })}
          />
          <Checkbox
            label="元数据采集失败"
            description="同一媒体库 15 秒内的失败合并通知，自动重试时不重复提醒。"
            checked={data.metadataFailure}
            onChange={(e) => set({ ...data, metadataFailure: e.target.checked })}
          />
        </Group>
        <Group>
          <Button disabled={!ready} onClick={() => submit("save")}>
            保存通知设置
          </Button>
          <Button
            variant="default"
            leftSection={<Send size={16} />}
            disabled={!ready}
            onClick={() => submit("test")}
          >
            发送测试通知
          </Button>
          {data.configured && (
            <Button
              variant="subtle"
              className="removeLibrary"
              color="red"
              onClick={() => submit("clear")}
            >
              移除通知配置
            </Button>
          )}
        </Group>
        {feedback}
      </Stack>
    </fieldset>
  );
}
