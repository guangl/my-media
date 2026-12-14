import { Button, Card, Drawer, Group, NativeSelect, Stack, Text, TextInput } from "@mantine/core";
import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { api } from "../../api/client";
import type { CatalogItem } from "../../gen/mymedia/v1/system_pb";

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

function artwork(src: string, width: number) {
  return (
    src.startsWith("https://image.tmdb.org/") && (
      <img src={src} alt="" width={width} loading="lazy" referrerPolicy="no-referrer" />
    )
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
  const [message, notify] = useState("");
  const [choices, choose] = useState<Record<string, string>>({});
  const endpoint = "/manage/collections/" + library;
  const query = useQuery({
    queryKey: ["collections", library],
    enabled: opened,
    queryFn: async ({ signal }) => {
      const res = await fetch(endpoint, { signal });
      if (!res.ok) throw new Error();
      return (await res.json()) as Report;
    },
  });
  const report = query.data;
  const items = selection.map((i) => i.id);
  async function change(action: string, fields: Record<string, unknown>) {
    setBusy(true);
    notify("");
    try {
      const res = await fetch(endpoint, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ action, revision: report?.revision, ...fields }),
      });
      if (!res.ok) notify("未保存，请核对最新合集和所选影片后重试。");
      else if (action === "create") setTitle("");
      await query.refetch();
    } catch {
      notify("无法连接服务端，请重试。");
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
      notify("已保存播放列表「" + group.title + "」，共 " + queue.length + " 部。");
    } catch {
      notify("播放列表保存失败，请检查影片状态。");
    } finally {
      setBusy(false);
    }
  }
  return (
    <>
      <Button
        variant="default"
        onClick={() => {
          notify("");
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
          {query.isError && <Button onClick={() => query.refetch()}>重新加载合集</Button>}
          {query.isLoading && <Text>正在读取合集…</Text>}
          {message && <Text role="status">{message}</Text>}
          {report && (
            <>
              <Group align="end">
                <TextInput
                  label="新合集名称"
                  maxLength={120}
                  value={title}
                  onChange={(e) => setTitle(e.currentTarget.value)}
                />
                <Button
                  disabled={busy || !title.trim() || !items.length}
                  onClick={() => change("create", { title, items })}
                >
                  用所选影片创建 ({items.length})
                </Button>
                <Button
                  variant="light"
                  disabled={busy}
                  onClick={() => change("display", { collapsed: !report.collapsed })}
                >
                  {report.collapsed ? "展开各部影片" : "合并展示系列"}
                </Button>
              </Group>
              {!items.length && (
                <Text size="sm" c="dimmed">
                  在片库勾选影片后，可创建合集或加入现有合集。
                </Text>
              )}
              {!report.groups.length && <Text>暂无电影合集</Text>}
              {report.groups.map((g) => {
                const id = g.id;
                const keys = g.items.map((f) => f.key);
                function move(index: number, step: number) {
                  const order = keys.slice();
                  order.splice(index + step, 0, ...order.splice(index, 1));
                  return change("order", { id, keys: order });
                }
                return (
                  <Card key={id} withBorder>
                    <Group>
                      {!g.hidden && artwork(g.poster, 70)}
                      <div>
                        <Text fw={600}>{g.title}</Text>
                        <Text size="sm">
                          {g.hidden
                            ? "已拆分"
                            : "已收录 " + g.owned + " 部 · 缺失 " + g.missing + " 部"}
                        </Text>
                      </div>
                      {id.startsWith("tmdb:") && (
                        <Button
                          disabled={busy}
                          variant="subtle"
                          onClick={() => {
                            if (g.hidden || window.confirm("恢复自动合集并清除手动调整？"))
                              void change("reset", { id });
                          }}
                        >
                          恢复自动合集
                        </Button>
                      )}
                    </Group>
                    {!g.hidden && (
                      <details key={String(report.collapsed)} open={!report.collapsed}>
                        <summary>影片与排序</summary>
                        <Stack mt="sm">
                          <Group>
                            {artwork(g.backdrop, 160)}
                            <Text size="sm">{g.summary}</Text>
                          </Group>
                          <Group gap="xs">
                            <Button
                              disabled={busy || !items.length}
                              onClick={() => change("add", { id, items })}
                            >
                              加入所选影片
                            </Button>
                            <Button
                              variant="default"
                              disabled={busy}
                              onClick={() => {
                                const name = window.prompt("合集名称", g.title);
                                if (name?.trim()) void change("rename", { id, title: name });
                              }}
                            >
                              重命名
                            </Button>
                            <Button
                              variant="default"
                              disabled={busy || !g.custom}
                              onClick={() => change("order", { id, keys: [] })}
                            >
                              按上映时间
                            </Button>
                            <Button
                              variant="subtle"
                              color="red"
                              disabled={busy}
                              onClick={() => {
                                if (window.confirm("拆分合集？影片、进度和已有播放列表都会保留。"))
                                  void change("split", { id });
                              }}
                            >
                              拆分合集
                            </Button>
                          </Group>
                          {g.items.map((f, i) => {
                            const version = selected(f);
                            return (
                              <Group key={f.key} wrap="nowrap">
                                {artwork(f.poster, 44)}
                                <div style={{ flex: 1, minWidth: 0 }}>
                                  <Text fw={500}>{f.title}</Text>
                                  <Text size="sm" c="dimmed">
                                    {f.date || "上映日期未知"} ·{" "}
                                    {f.versions.length
                                      ? version
                                        ? f.versions.length + " 个版本"
                                        : "暂不可播放"
                                      : f.future
                                        ? "未上映"
                                        : f.date
                                          ? "缺失"
                                          : "待确认"}
                                  </Text>
                                  {version && f.versions.length > 1 && (
                                    <NativeSelect
                                      aria-label={f.title + " 播放版本"}
                                      value={version.id}
                                      data={f.versions.map((v) => ({
                                        value: v.id,
                                        label: v.path,
                                        disabled: !v.playable,
                                      }))}
                                      onChange={(e) =>
                                        choose({ ...choices, [f.key]: e.currentTarget.value })
                                      }
                                    />
                                  )}
                                </div>
                                <Group gap={2}>
                                  <Button
                                    size="xs"
                                    variant="subtle"
                                    disabled={busy || i === 0}
                                    onClick={() => move(i, -1)}
                                  >
                                    上移
                                  </Button>
                                  <Button
                                    size="xs"
                                    variant="subtle"
                                    disabled={busy || i === keys.length - 1}
                                    onClick={() => move(i, 1)}
                                  >
                                    下移
                                  </Button>
                                  <Button
                                    size="xs"
                                    variant="subtle"
                                    color="red"
                                    disabled={busy}
                                    onClick={() => change("remove", { id, key: f.key })}
                                  >
                                    移出
                                  </Button>
                                </Group>
                              </Group>
                            );
                          })}
                          <Button
                            disabled={busy || !g.items.some(selected)}
                            onClick={() => save(g)}
                          >
                            按当前顺序保存播放列表
                          </Button>
                        </Stack>
                      </details>
                    )}
                  </Card>
                );
              })}
            </>
          )}
        </Stack>
      </Drawer>
    </>
  );
}
