import { useState } from "react";
import { useQuery } from "@tanstack/react-query";
import {
  Button,
  Checkbox,
  Group,
  NativeSelect,
  PasswordInput,
  Stack,
  TextInput,
} from "@mantine/core";
import { ConnectError } from "@connectrpc/connect";
import { api } from "./api";
import type { Library, GetStatusResponse, ServiceConfig } from "./gen/mymedia/v1/system_pb";

function useAction() {
  const [busy, setBusy] = useState(false);
  const [note, setNote] = useState("");
  async function run(action: () => Promise<string>) {
    setBusy(true);
    setNote("");
    try {
      setNote(await action());
    } catch (e) {
      setNote(e instanceof ConnectError ? e.rawMessage : "请求失败，请检查服务连接");
    } finally {
      setBusy(false);
    }
  }
  return { run, busy, feedback: note && <p role="status">{note}</p> };
}

export function Settings({ data, refresh }: { data: GetStatusResponse; refresh: () => void }) {
  const [name, setName] = useState(data.serverName);
  const [capacity, setCapacity] = useState(String(data.cacheGib));
  const [limit, setLimit] = useState(String(data.scanLimit));
  const { run, busy, feedback } = useAction();
  return (
    <section className="panel">
      <details>
        <summary>系统设置与服务连接</summary>
        <Stack mt="lg">
          <div className="pair">
            <TextInput label="服务器名称" value={name} onChange={(e) => setName(e.target.value)} />
            <NativeSelect
              label="同时扫描的媒体库上限"
              data={["1", "2", "3", "4"]}
              value={limit}
              onChange={(e) => setLimit(e.target.value)}
            />
          </div>
          <TextInput
            type="number"
            min={1}
            max={65536}
            label="缓存上限（GiB）"
            value={capacity}
            onChange={(e) => setCapacity(e.target.value)}
          />
          <div>
            派生缓存 · {data.cacheMib.toFixed(1)} MiB<p>{data.cacheDir}</p>
          </div>
          <Group>
            <Button
              disabled={busy}
              color="teal"
              onClick={() =>
                run(async () => {
                  await api.updateSettings({
                    serverName: name,
                    cacheGib: Number(capacity),
                    scanLimit: Number(limit),
                  });
                  refresh();
                  return "设置已保存";
                })
              }
            >
              保存系统设置
            </Button>
            <Button
              variant="light"
              disabled={busy}
              onClick={() => {
                if (confirm("清空可重新生成的派生缓存？"))
                  void run(async () => {
                    await api.updateSettings({ clearCache: true });
                    refresh();
                    return "缓存已清空";
                  });
              }}
            >
              清空缓存
            </Button>
            <Button
              variant="light"
              disabled={busy}
              onClick={() => run(async () => (await api.services({ action: "redis" })).result)}
            >
              检查 Redis
            </Button>
          </Group>
          {feedback}
          <Services />
        </Stack>
      </details>
    </section>
  );
}

function Services() {
  const providers = ["tmdb", "bangumi", "sublarr", "ani-rss", "qbittorrent"];
  const [provider, setProvider] = useState("tmdb");
  const query = useQuery({
    queryKey: ["services"],
    queryFn: () => api.services({ action: "list" }),
  });
  const row = query.data?.services.find((s) => s.provider === provider);
  return (
    <>
      <h2>元数据来源与外部服务</h2>
      <NativeSelect
        label="服务"
        data={providers.map((value) => ({
          value,
          label:
            value + (query.data?.services.some((s) => s.provider === value) ? " · 已配置" : ""),
        }))}
        value={provider}
        onChange={(e) => setProvider(e.target.value)}
      />
      {query.isError ? (
        <p className="warn">读取服务配置失败</p>
      ) : (
        query.data && (
          <Service
            key={provider}
            provider={provider}
            row={row}
            refresh={() => void query.refetch()}
          />
        )
      )}
    </>
  );
}
function Service({
  provider,
  row,
  refresh,
}: {
  provider: string;
  row?: ServiceConfig;
  refresh: () => void;
}) {
  const [endpoint, setEndpoint] = useState(row?.endpoint ?? "");
  const [username, setUser] = useState(row?.username ?? "");
  const [secret, setSecret] = useState("");
  const { run, busy, feedback } = useAction();
  function submit(action: string) {
    if (action === "remove" && !confirm("移除此服务的连接配置？")) return;
    void run(async () => {
      const reply = await api.services({
        provider,
        action,
        endpoint: action === "remove" ? row?.endpoint : endpoint,
        username,
        secret,
      });
      if (action !== "test") {
        setSecret("");
        if (action === "remove") {
          setEndpoint("");
          setUser("");
        }
        refresh();
      }
      return reply.result;
    });
  }
  return (
    <fieldset disabled={busy}>
      <Stack>
        {!["tmdb", "bangumi"].includes(provider) && (
          <TextInput
            label="服务根地址"
            placeholder="http://主机:端口"
            value={endpoint}
            onChange={(e) => setEndpoint(e.target.value)}
          />
        )}
        {provider === "qbittorrent" && (
          <TextInput label="用户名" value={username} onChange={(e) => setUser(e.target.value)} />
        )}
        <PasswordInput
          label={
            provider === "qbittorrent"
              ? "密码"
              : provider === "ani-rss"
                ? "API Key"
                : "访问令牌或 API Key"
          }
          autoComplete="new-password"
          value={secret}
          onChange={(e) => setSecret(e.target.value)}
          description={
            row?.hasSecret
              ? "地址和用户名不变时，留空沿用已保存的凭据"
              : "凭据保存在服务端，建议使用专用密钥。"
          }
        />
        <Group>
          <Button color="teal" onClick={() => submit("save")}>
            保存连接
          </Button>
          <Button variant="light" onClick={() => submit("test")}>
            测试接口
          </Button>
          {row && (
            <Button color="red" variant="subtle" onClick={() => submit("remove")}>
              移除配置
            </Button>
          )}
        </Group>
        {feedback}
      </Stack>
    </fieldset>
  );
}

export function Schedule({ library: l, refresh }: { library: Library; refresh: () => void }) {
  const [cron, setCron] = useState(l.cron);
  const [naming, setNaming] = useState(l.naming);
  const [idleOnly, setIdle] = useState(l.idleOnly);
  const [priority, setPriority] = useState("1");
  const [dependsOn, setParent] = useState("");
  const [open, setOpen] = useState(false);
  const { run, busy, feedback } = useAction();
  const tasks = useQuery({
    queryKey: ["options", l.id],
    queryFn: () => api.listTasks({}),
    enabled: open,
  });
  return (
    <>
      <details onToggle={(e) => setOpen(e.currentTarget.open)}>
        <summary>扫描计划与命名</summary>
        <Stack mt="md">
          <TextInput
            label="Cron（北京时间）"
            description="分 时 日 月 星期，星期用 MON–SUN 或 *。留空关闭。"
            placeholder="0 3 * * *"
            value={cron}
            onChange={(e) => setCron(e.target.value)}
          />
          {l.nextScan && <span>下次扫描 · {new Date(l.nextScan).toLocaleString("zh-CN")}</span>}
          <Checkbox
            label="定时任务仅在没有其他扫描时启动"
            checked={idleOnly}
            onChange={(e) => setIdle(e.target.checked)}
          />
          <TextInput
            label="命名模板"
            description="可用 {title}、{year}、{season}、{episode}、{quality}。只保存模板，扫描不会改名。"
            value={naming}
            onChange={(e) => setNaming(e.target.value)}
          />
          <Group>
            <Button
              color="teal"
              variant="light"
              disabled={busy}
              onClick={() =>
                run(async () => {
                  await api.updateLibrary({ id: l.id, cron, naming, idleOnly });
                  refresh();
                  return "计划和命名模板已保存";
                })
              }
            >
              保存计划
            </Button>
          </Group>
          <div className="pair">
            <NativeSelect
              label="手动扫描的前置任务"
              value={dependsOn}
              onChange={(e) => setParent(e.target.value)}
              data={[
                { value: "", label: "无" },
                ...(tasks.data?.tasks ?? [])
                  .filter(
                    (t) =>
                      t.library !== l.name && ["queued", "running", "paused"].includes(t.status),
                  )
                  .map((t) => ({ value: t.id, label: t.library })),
              ]}
            />
            <TextInput
              type="number"
              min={-10}
              max={10}
              label="优先级（-10 至 10）"
              value={priority}
              onChange={(e) => setPriority(e.target.value)}
            />
          </div>
          <Group>
            <Button
              color="teal"
              disabled={busy}
              onClick={() =>
                run(async () => {
                  await api.manageTask({
                    action: "scan",
                    id: l.id,
                    dependsOn,
                    priority: Number(priority),
                  });
                  return "任务已提交";
                })
              }
            >
              按条件扫描
            </Button>
          </Group>
          {feedback}
        </Stack>
      </details>
    </>
  );
}
