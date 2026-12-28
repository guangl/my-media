import { readJson } from "../../api/management";
import { useQuery } from "@tanstack/react-query";
import { Button, TextInput, PasswordInput, Group, Stack } from "@mantine/core";
import { useState } from "react";
import { api } from "../../api/client";
import type { ServiceConfig } from "../../gen/mymedia/v1/system_pb";
import { useAction } from "../common/useAction";
import type { ActionFeedback } from "../ui/Notice";
import { ActionNotice, Notice } from "../ui/Notice";
import { Panel } from "../ui/Panel";
import { message } from "../common/message";

const environment: Record<string, string> = {
  tmdb: "MYMEDIA_TMDB_API_KEY",
  bangumi: "MYMEDIA_BANGUMI_TOKEN",
  qbittorrent:
    "MYMEDIA_QBITTORRENT_URL、MYMEDIA_QBITTORRENT_USERNAME 和 MYMEDIA_QBITTORRENT_PASSWORD",
};

const services = [
  [
    "tmdb",
    "TMDB",
    "电影与剧集",
    "需要海报、简介、演员和评分时，填写读取令牌或 API Key。未配置时，电影保留本地识别结果。",
  ],
  [
    "bangumi",
    "Bangumi",
    "番剧资料",
    "公开资料可直接采集，补充角色、声优和评分。仅在需要授权访问时填写个人令牌。",
  ],
  [
    "qbittorrent",
    "qBittorrent",
    "下载保护",
    "用它下载到媒体目录时再连接。扫描会避开下载中的文件，整理前也能核对种子占用。",
  ],
] as const;

type Connections = {
  host: string;
  port: number;
  user: string;
  database: string;
  source: string;
  redisManaged: boolean;
  redisEnabled: boolean;
};
async function connections(): Promise<Connections> {
  return readJson("/manage/connections", { cache: "no-store" });
}

export function Services() {
  const query = useQuery({
    queryKey: ["services"],
    queryFn: () => api.services({ action: "list" }),
  });
  const info = useQuery({ queryKey: ["connections"], queryFn: connections, retry: false });
  const pg = info.data;
  const postgres = useAction();
  const redis = useAction();
  function service(provider: string, title: string, feature: string, description: string) {
    const row = query.data?.services.find((s) => s.provider === provider);
    const managed = provider === "redis" && pg?.redisManaged;
    return (
      <details className="serviceCard" key={provider}>
        <summary aria-label={title + " 连接设置"}>
          <span>
            <strong>
              {title} · {feature}
            </strong>
            <span className="serviceDescription">{description}</span>
          </span>
          <span className="serviceState">
            {managed || row?.endpoint === ""
              ? "环境变量"
              : !query.data
                ? ""
                : row
                  ? "已配置"
                  : "配置"}
          </span>
        </summary>
        {managed ? (
          <Stack>
            <p>
              由 MYMEDIA_REDIS_URL 管理。候选缓存
              {pg.redisEnabled
                ? "已启用"
                : "未启用，可将 MYMEDIA_CACHE_CANDIDATES 设为 1 后重新创建容器"}
              。
            </p>
            <Button
              disabled={redis.busy}
              onClick={() =>
                redis.run(async () => {
                  // The managed probe reports availability in the text of a successful RPC.
                  const { result } = await api.services({ action: "redis" });
                  return result === "Redis · 读写正常" ? result : { error: result };
                })
              }
            >
              检查 Redis
            </Button>
            <ActionNotice result={redis.feedback} />
          </Stack>
        ) : query.data ? (
          <Service provider={provider} row={row} refresh={() => void query.refetch()} />
        ) : (
          <Notice kind={query.isPending ? "info" : "warning"}>
            {query.isPending ? "正在读取服务配置…" : "暂时无法读取配置"}
          </Notice>
        )}
      </details>
    );
  }
  return (
    <>
      <Panel id="database" title="数据库与缓存">
        <Stack gap="sm">
          <details className="serviceCard">
            <summary aria-label="PostgreSQL 连接设置">
              <span>
                <strong>PostgreSQL · 主数据库</strong>
                <span className="serviceDescription">
                  保存媒体库、观看进度和服务配置。更换连接不会自动迁移数据。
                </span>
              </span>
              <span className="serviceState">
                {pg ? "已连接" : info.isError ? "检测失败" : "读取中"}
              </span>
            </summary>
            {pg && (
              <>
                <div className="pair">
                  <TextInput label="数据库主机" readOnly value={pg.host} />
                  <TextInput label="数据库端口" readOnly value={pg.port} />
                  <TextInput label="数据库名称" readOnly value={pg.database} />
                  <TextInput label="数据库用户" readOnly value={pg.user} />
                </div>
                <p>
                  {pg.source === "MYMEDIA_DATABASE_URL"
                    ? "由服务端环境变量 MYMEDIA_DATABASE_URL 管理。请在 Docker Compose 的环境变量或 env_file 中修改，重新创建容器后生效。"
                    : "连接保存在服务端 " + pg.source + "，修改后重启服务生效。"}
                </p>
              </>
            )}
            <Button
              loading={postgres.busy}
              onClick={() =>
                postgres.run(async () => {
                  const result = await info.refetch();
                  return result.isError
                    ? { error: "连接失败，请检查 PostgreSQL 服务和连接配置" }
                    : "PostgreSQL 查询成功";
                })
              }
            >
              测试数据库连接
            </Button>
            <ActionNotice result={postgres.feedback} />
          </details>
          {info.isError ? (
            <Notice kind="error">连接信息读取失败，请重新测试数据库连接。</Notice>
          ) : (
            pg &&
            service(
              "redis",
              "Redis",
              "搜索缓存",
              "可选。缓存在线匹配的候选结果，减少重复查询。移除后仍可正常搜索。",
            )
          )}
        </Stack>
      </Panel>
      <Panel
        id="services"
        title="外部服务"
        description="本地扫描和播放可以跳过全部连接。在线匹配会发送片名和年份，剧集还会查询 TVmaze 的公开资料。"
      >
        <Stack gap="sm">
          {query.isError && <Notice kind="error">读取服务配置失败</Notice>}
          {services.map(([provider, title, feature, description]) =>
            service(provider, title, feature, description),
          )}
        </Stack>
      </Panel>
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
  const tmdb = provider === "tmdb";
  const managed = row?.endpoint === "";
  const [endpoint, setEndpoint] = useState(row?.endpoint ?? "");
  const [username, setUser] = useState(row?.username ?? "");
  const [secret, setSecret] = useState("");
  const [busy, setBusy] = useState(false);
  const [feedback, report] = useState<ActionFeedback>();
  async function submit(action: string) {
    if (action === "remove" && !confirm("移除此服务的连接配置？")) return;
    setBusy(true);
    report(undefined);
    try {
      const reply = await api.services({
        provider,
        action,
        endpoint: action === "remove" ? row?.endpoint : endpoint,
        username,
        secret,
      });
      if (action !== "test") {
        if (!tmdb || action === "remove") setSecret("");
        if (action === "remove") {
          setEndpoint("");
          setUser("");
        }
        refresh();
      }
      report({ ok: true, text: reply.result });
    } catch (e) {
      report({ ok: false, text: message(e) + (action === "verify_save" ? "，本次未保存" : "") });
    } finally {
      setBusy(false);
    }
  }
  return (
    <fieldset disabled={busy} onChange={() => report(undefined)}>
      <Stack>
        {!managed && !["tmdb", "bangumi"].includes(provider) && (
          <TextInput
            label={provider === "redis" ? "Redis 地址" : "服务根地址"}
            placeholder={provider === "redis" ? "redis://主机:6379/0" : "http://主机:端口"}
            autoComplete="off"
            value={endpoint}
            onChange={(e) => setEndpoint(e.target.value)}
          />
        )}
        {!managed && ["qbittorrent", "redis"].includes(provider) && (
          <TextInput
            label={provider === "redis" ? "Redis 用户名（可选）" : "用户名"}
            autoComplete="off"
            value={username}
            onChange={(e) => setUser(e.target.value)}
          />
        )}
        {managed ? (
          <p>由 Docker Compose 环境变量 {environment[provider]} 管理</p>
        ) : tmdb ? (
          <TextInput
            label="访问令牌或 API Key"
            autoComplete="off"
            placeholder={row?.hasSecret ? "已保存，留空沿用当前密钥" : "输入 TMDB 密钥"}
            value={secret}
            onChange={(e) => setSecret(e.target.value)}
            description={`也可通过 ${environment[provider]} 配置`}
          />
        ) : (
          <PasswordInput
            label={
              provider === "qbittorrent"
                ? "密码"
                : provider === "redis"
                  ? "Redis 密码（可选）"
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
        )}
        <Group>
          {!managed && <Button onClick={() => submit("verify_save")}>验证并保存</Button>}
          <Button variant="light" onClick={() => submit("test")}>
            测试接口
          </Button>
          {row && !managed && (
            <Button color="red" variant="subtle" onClick={() => submit("remove")}>
              移除配置
            </Button>
          )}
        </Group>
        <ActionNotice result={feedback} />
      </Stack>
    </fieldset>
  );
}
