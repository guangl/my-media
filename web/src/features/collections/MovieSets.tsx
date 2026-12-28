import { EmptyState } from "../ui/EmptyState";
import type { ActionFeedback } from "../ui/Notice";
import { ActionNotice, Notice } from "../ui/Notice";
import { postJson, readJson } from "../../api/management";
import {
  ActionIcon,
  Button,
  Menu,
  Drawer,
  Group,
  Select,
  Stack,
  Text,
  TextInput,
} from "@mantine/core";
import { ArrowDown, ArrowUp, Film as FilmIcon, ListMusic, MoreHorizontal, X } from "lucide-react";
import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { api } from "../../api/client";
import type { CatalogItem } from "../../gen/mymedia/v1/system_pb";
import "./movieSets.css";

type Film = {
  key: string;
  title: string;
  date: string;
  poster: string;
  future: boolean;
  versions: { id: string; path: string; playable: boolean }[];
};
type Collection = {
  id: string;
  title: string;
  summary: string;
  poster: string;
  backdrop: string;
  custom: boolean;
  hidden: boolean;
  owned: number;
  missing: number;
  items: Film[];
};
type Report = { revision: number; collapsed: boolean; groups: Collection[] };

function artwork(src: string) {
  return (
    <span className="setPoster">
      <FilmIcon size={20} aria-hidden />
      {(src.startsWith("https://image.tmdb.org/t/p/") || src.startsWith("/images/posters/")) && (
        <img
          src={src.replace("https://image.tmdb.org/t/p/", "/images/tmdb/")}
          alt=""
          loading="lazy"
          referrerPolicy="no-referrer"
          onError={(e) => {
            e.currentTarget.hidden = true;
          }}
          onLoad={(e) => {
            e.currentTarget.hidden = false;
          }}
        />
      )}
    </span>
  );
}

// HTTP on a LAN may lack crypto.randomUUID.
function playlistId() {
  const bytes = crypto.getRandomValues(new Uint8Array(16));
  bytes[6] = (bytes[6] & 15) | 64;
  bytes[8] = (bytes[8] & 63) | 128;
  return Array.from(
    bytes,
    (v, i) => ([4, 6, 8, 10].includes(i) ? "-" : "") + v.toString(16).padStart(2, "0"),
  ).join("");
}

export function MovieSets({ library, selection }: { library: string; selection: CatalogItem[] }) {
  const [opened, open] = useState(false);
  const [title, setTitle] = useState("");
  const [busy, setBusy] = useState(false);
  const [message, notify] = useState<ActionFeedback>();
  const [choices, choose] = useState<Record<string, string>>({});
  const endpoint = "/manage/collections/" + library;
  const query = useQuery({
    queryKey: ["collections", library],
    enabled: opened,
    queryFn: async ({ signal }) => {
      return readJson<Report>(endpoint, { signal });
    },
  });
  const report = query.data;
  const items = selection.map((i) => i.id);
  async function change(action: string, fields: Record<string, unknown>) {
    setBusy(true);
    notify(undefined);
    try {
      const res = await postJson(endpoint, { action, revision: report?.revision, ...fields });
      if (!res.ok) notify({ ok: false, text: "未保存，请核对最新合集和所选影片后重试。" });
      else if (action === "create") setTitle("");
      await query.refetch();
    } catch {
      notify({ ok: false, text: "无法连接服务端，请重试。" });
    } finally {
      setBusy(false);
    }
  }
  function selected(film: Film) {
    const available = film.versions.filter((v) => v.playable);
    return available.find((v) => v.id === choices[film.key]) ?? available[0];
  }
  async function save(group: Collection) {
    const queue = group.items.flatMap((f) => selected(f)?.id ?? []);
    setBusy(true);
    try {
      await api.shelf({
        action: "save",
        playlist: { id: playlistId(), title: group.title, items: queue, coverId: queue[0] },
      });
      notify({
        ok: true,
        text: "已保存播放列表「" + group.title + "」，共 " + queue.length + " 部。",
      });
    } catch {
      notify({ ok: false, text: "播放列表保存失败，请检查影片状态。" });
    } finally {
      setBusy(false);
    }
  }
  return (
    <>
      <Button
        variant="default"
        onClick={() => {
          notify(undefined);
          open(true);
        }}
      >
        电影合集
      </Button>
      <Drawer
        opened={opened}
        onClose={() => open(false)}
        title="电影合集"
        position="right"
        size="xl"
      >
        <Stack>
          {query.isError && (
            <Notice
              kind="error"
              action={{ label: "重新加载合集", onClick: () => void query.refetch() }}
            >
              无法读取电影合集
            </Notice>
          )}
          {query.isLoading && <Notice>正在读取合集…</Notice>}
          <ActionNotice result={message} />
          {report && (
            <>
              <Group justify="space-between" gap="xs">
                <Text size="sm" c="dimmed">
                  {items.length
                    ? `已选择 ${items.length} 部影片`
                    : "在片库勾选影片后，可创建合集或加入现有合集。"}
                </Text>
                <Button
                  variant="subtle"
                  size="compact-sm"
                  disabled={busy}
                  onClick={() => change("display", { collapsed: !report.collapsed })}
                >
                  {report.collapsed ? "展开各部影片" : "合并展示系列"}
                </Button>
              </Group>
              {!!items.length && (
                <Group align="end" gap="xs">
                  <TextInput
                    style={{ flex: "1 1 150px" }}
                    label="新合集名称"
                    maxLength={120}
                    value={title}
                    onChange={(e) => setTitle(e.currentTarget.value)}
                  />
                  <Button
                    disabled={busy || !title.trim()}
                    onClick={() => change("create", { title, items })}
                  >
                    用所选影片创建 ({items.length})
                  </Button>
                </Group>
              )}
              {!report.groups.length && <EmptyState icon={FilmIcon}>暂无电影合集</EmptyState>}
              {report.groups.map((g) => {
                const id = g.id;
                const keys = g.items.map((f) => f.key);
                function move(index: number, step: number) {
                  const order = keys.slice();
                  order.splice(index + step, 0, ...order.splice(index, 1));
                  return change("order", { id, keys: order });
                }
                if (g.hidden)
                  return (
                    <Group key={id} className="movieSet" justify="space-between" p="md">
                      <div>
                        <strong>{g.title}</strong>
                        <Text size="sm" c="dimmed">
                          已拆分
                        </Text>
                      </div>
                      {id.startsWith("tmdb:") && (
                        <Button
                          variant="light"
                          disabled={busy}
                          onClick={() => change("reset", { id })}
                        >
                          恢复自动合集
                        </Button>
                      )}
                    </Group>
                  );
                return (
                  <details
                    className="movieSet"
                    key={id + report.collapsed}
                    open={!report.collapsed}
                  >
                    <summary>
                      {artwork(g.poster || g.items[0]?.poster || "")}
                      <span>
                        <strong>{g.title}</strong>
                        <small>
                          已收录 {g.owned} 部 · 缺失 {g.missing} 部
                        </small>
                      </span>
                    </summary>
                    {g.summary && <p className="setSummary">{g.summary}</p>}
                    <div className="setTools">
                      <strong>影片与排序</strong>
                      {!!items.length && (
                        <Button
                          size="compact-sm"
                          variant="light"
                          disabled={busy}
                          onClick={() => change("add", { id, items })}
                        >
                          加入所选影片
                        </Button>
                      )}
                      <Menu position="bottom-end" shadow="md">
                        <Menu.Target>
                          <ActionIcon
                            variant="subtle"
                            size="lg"
                            aria-label="管理合集"
                            disabled={busy}
                          >
                            <MoreHorizontal size={20} />
                          </ActionIcon>
                        </Menu.Target>
                        <Menu.Dropdown>
                          <Menu.Item
                            onClick={() => {
                              const name = window.prompt("合集名称", g.title);
                              if (name?.trim()) void change("rename", { id, title: name });
                            }}
                          >
                            重命名
                          </Menu.Item>
                          <Menu.Item
                            disabled={!g.custom}
                            onClick={() => change("order", { id, keys: [] })}
                          >
                            按上映时间
                          </Menu.Item>
                          {id.startsWith("tmdb:") && (
                            <Menu.Item
                              onClick={() => {
                                if (window.confirm("恢复自动合集并清除手动调整？"))
                                  void change("reset", { id });
                              }}
                            >
                              恢复自动合集
                            </Menu.Item>
                          )}
                          <Menu.Divider />
                          <Menu.Item
                            color="red"
                            onClick={() => {
                              if (window.confirm("拆分合集？影片、进度和已有播放列表都会保留。"))
                                void change("split", { id });
                            }}
                          >
                            拆分合集
                          </Menu.Item>
                        </Menu.Dropdown>
                      </Menu>
                    </div>
                    <ol className="setFilms">
                      {g.items.map((f, i) => {
                        const version = selected(f);
                        return (
                          <li key={f.key}>
                            {artwork(f.poster)}
                            <div className="setFilmInfo">
                              <strong>{f.title}</strong>
                              <small>
                                {f.date || "上映日期未知"}
                                <span data-available={!!version}>
                                  {version
                                    ? f.versions.length + " 个版本"
                                    : f.versions.length
                                      ? "暂不可播放"
                                      : f.future
                                        ? "未上映"
                                        : f.date
                                          ? "缺失"
                                          : "待定"}
                                </span>
                              </small>
                              {version && f.versions.length > 1 && (
                                <Select
                                  aria-label={f.title + " 播放版本"}
                                  value={version.id}
                                  data={f.versions.map((v) => ({
                                    value: v.id,
                                    label: v.path,
                                    disabled: !v.playable,
                                  }))}
                                  onChange={(next) => choose({ ...choices, [f.key]: next ?? "" })}
                                />
                              )}
                            </div>
                            <div className="setActions">
                              <ActionIcon
                                variant="subtle"
                                aria-label="上移"
                                title="上移"
                                disabled={busy || i === 0}
                                onClick={() => move(i, -1)}
                              >
                                <ArrowUp size={16} />
                              </ActionIcon>
                              <ActionIcon
                                variant="subtle"
                                aria-label="下移"
                                title="下移"
                                disabled={busy || i === keys.length - 1}
                                onClick={() => move(i, 1)}
                              >
                                <ArrowDown size={16} />
                              </ActionIcon>
                              <ActionIcon
                                variant="subtle"
                                aria-label="移出"
                                title="移出"
                                disabled={busy}
                                onClick={() => change("remove", { id, key: f.key })}
                              >
                                <X size={16} />
                              </ActionIcon>
                            </div>
                          </li>
                        );
                      })}
                    </ol>
                    <Group justify="flex-end" p="sm">
                      <Button
                        variant="light"
                        leftSection={<ListMusic size={16} />}
                        disabled={busy || !g.items.some(selected)}
                        onClick={() => save(g)}
                      >
                        按当前顺序保存播放列表
                      </Button>
                    </Group>
                  </details>
                );
              })}
            </>
          )}
        </Stack>
      </Drawer>
    </>
  );
}
