import { useState } from "react";
import { ActionIcon, Button, Group, Menu, Stack, Text } from "@mantine/core";
import { useQuery } from "@tanstack/react-query";
import {
  ArrowLeft,
  Download,
  Ellipsis,
  ListChecks,
  Plus,
  RefreshCw,
  ScrollText,
} from "lucide-react";
import { subscriptionRequest } from "../../api/client";
import { Notice } from "../ui/Notice";
import { DownloadTasks } from "./DownloadTasks";
import { Editor } from "./Editor";
import { List } from "./List";
import { MediaTypes } from "./MediaTypes";
import { VideoSearch } from "./VideoSearch";
import { WorkSearch } from "./WorkSearch";
import { isVideoKind, labels } from "./model";
import type { Kind } from "./model";
import { People } from "./people/People";
import { visiblePeople } from "./people/model";
import { subscriptionOptions } from "./queries";
import "./list.css";
import "./calendar.css";

export function Subscriptions() {
  const [kind, setKind] = useState<Kind | null>(null);
  const [tab, setTab] = useState("我的订阅");
  const [selecting, setSelecting] = useState(false);
  const [editorId, setEditorId] = useState<string>();
  const [notice, setNotice] = useState("");
  const [busy, setBusy] = useState(false);
  const query = useQuery({
    ...subscriptionOptions,
    refetchInterval: tab === "下载任务" ? 10000 : false,
  });
  const data = query.data;
  const editing = editorId && data?.items.find((item) => item.id === editorId);
  async function run(action: string, body: unknown = {}) {
    setBusy(true);
    setNotice("");
    try {
      await subscriptionRequest(action, body);
      await query.refetch();
      if (action === "toggle") setSelecting(false);
    } catch (e) {
      setNotice(String(e));
      throw e;
    } finally {
      setBusy(false);
    }
  }
  function send(action: string, body: unknown = {}) {
    return run(action, body).catch(() => undefined);
  }
  if (!data)
    return (
      <main>
        <h1>订阅</h1>
        <Notice
          kind={query.isError ? "error" : "info"}
          action={{
            label: "重新连接",
            onClick: () => void query.refetch(),
            disabled: query.isFetching,
          }}
        >
          {query.error?.message || "正在连接订阅服务"}
        </Notice>
      </main>
    );
  const people = visiblePeople(data.people, data.kinds);
  return (
    <main>
      <div className="heading subHeadingBar">
        <div>
          <h1>{kind ? labels[kind] : tab === "我的订阅" ? "订阅" : tab}</h1>
          {tab === "我的订阅" && (
            <p>
              <span
                className="subState"
                data-state={data.preview ? "模拟" : data.live ? "订阅中" : "待补齐"}
              >
                {data.preview ? "仅模拟" : data.live ? "自动调度中" : "调度已暂停"}
              </span>
              {data.items.filter((r) => r.enabled).length} 部作品已启用
              {people.length > 0 && " · " + people.length + " 项人物订阅"}
            </p>
          )}
        </div>
        {tab === "我的订阅" ? (
          <Group gap="xs" wrap="nowrap">
            <Button
              leftSection={<Plus size={17} />}
              onClick={() => {
                setNotice("");
                setTab("添加订阅");
              }}
            >
              添加订阅
            </Button>
            <Menu position="bottom-end" shadow="md" width={180}>
              <Menu.Target>
                <ActionIcon size={44} aria-label="更多操作">
                  <Ellipsis size={20} />
                </ActionIcon>
              </Menu.Target>
              <Menu.Dropdown>
                <Menu.Item
                  leftSection={<RefreshCw size={16} />}
                  disabled={busy}
                  onClick={() => send("refresh")}
                >
                  {data.preview ? "模拟检查" : "检查更新"}
                </Menu.Item>
                <Menu.Item
                  leftSection={<ListChecks size={16} />}
                  onClick={() => setSelecting(true)}
                >
                  批量管理
                </Menu.Item>
                <Menu.Divider />
                {(
                  [
                    ["下载任务", Download],
                    ["运行记录", ScrollText],
                  ] as const
                ).map(([t, Icon]) => (
                  <Menu.Item leftSection={<Icon size={16} />} key={t} onClick={() => setTab(t)}>
                    {t}
                  </Menu.Item>
                ))}
              </Menu.Dropdown>
            </Menu>
          </Group>
        ) : (
          <Button
            variant="subtle"
            leftSection={<ArrowLeft size={16} />}
            onClick={() => {
              setNotice("");
              if (kind) setKind(null);
              else setTab("我的订阅");
            }}
          >
            {kind ? "返回类型" : "返回订阅"}
          </Button>
        )}
      </div>
      <Stack>
        {notice && !editing && <Notice kind="error">{notice}</Notice>}
        {tab === "我的订阅" && !selecting && <People rules={people} busy={busy} send={send} />}
        {tab === "我的订阅" && (
          <List
            items={data.items}
            hasPeople={people.length > 0}
            selecting={selecting}
            closeSelection={() => setSelecting(false)}
            open={setEditorId}
            toggle={(keys, enabled) => send("toggle", { keys, enabled })}
          />
        )}
        {tab === "添加订阅" &&
          (!kind ? (
            <MediaTypes kinds={data.kinds} people={!!data.people} choose={setKind} />
          ) : isVideoKind(kind) ? (
            <VideoSearch key={kind} kind={kind} data={data} busy={busy} send={send} />
          ) : (
            <WorkSearch key={kind} kind={kind} data={data} refresh={() => query.refetch()} />
          ))}
        {tab === "下载任务" && <DownloadTasks data={data} send={send} />}
        {tab === "运行记录" &&
          data.events.map((e, i) => (
            <Text key={i}>
              {new Date(e.at * 1000).toLocaleString("zh-CN", {
                month: "numeric",
                day: "numeric",
                hour: "2-digit",
                minute: "2-digit",
              })}{" "}
              · {e.text}
            </Text>
          ))}
        {editing && <Editor item={editing} close={() => setEditorId(undefined)} run={run} />}
      </Stack>
    </main>
  );
}
