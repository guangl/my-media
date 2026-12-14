import { useQuery } from "@tanstack/react-query";
import { Button, TextInput, PasswordInput, NativeSelect, Group, Stack } from "@mantine/core";
import { useState } from "react";
import { api } from "../../api/client";
import type { ServiceConfig } from "../../gen/mymedia/v1/system_pb";
import { useAction } from "./useAction";

export function Services() {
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
          <Button color="cyan" onClick={() => submit("save")}>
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
