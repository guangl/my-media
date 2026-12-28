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
import {
  ArrowDown,
  ArrowUp,
  Film as FilmIcon,
  ListMusic,
  ListPlus,
  MoreHorizontal,
  ChevronDown,
  ChevronLeft,
  X,
} from "lucide-react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import type { Collection, Film, Report } from "./model";
import { missingKeys } from "./model";
import { api, subscriptionRequest } from "../../api/client";
import { useState } from "react";
import type { CatalogItem } from "../../gen/mymedia/v1/system_pb";
import "./movieSets.css";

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

export function useMovieSets(library: string, enabled: boolean) {
  const [mergeOverride, setMerge] = useState<boolean>();
  const [target, setTarget] = useState<string | null>(null);
  const endpoint = "/manage/collections/" + library;
  const query = useQuery({
    queryKey: ["collections", library],
    enabled,
    refetchInterval: target === null ? 30000 : 15000,
    queryFn: ({ signal }) => readJson<Report>(endpoint, { signal }),
  });
  return { query, endpoint, library, target, setTarget, mergeOverride, setMerge };
}

type Progress = {
  states: Record<string, string>;
  added: number;
  failed: string[];
  live: boolean;
  preview: boolean;
};

export function MovieSets({
  sets,
  selection,
}: {
  sets: ReturnType<typeof useMovieSets>;
  selection: CatalogItem[];
}) {
  const { query, endpoint, library, target, setTarget } = sets;
  const [expanded, expand] = useState("");
  const [editing, edit] = useState(false);
  const client = useQueryClient();
  const [title, setTitle] = useState("");
  const [busy, setBusy] = useState(false);
  const [message, notify] = useState<ActionFeedback>();
  const [choices, choose] = useState<Record<string, string>>({});
  const report = query.data;
  const active = target || expanded;
  const current = report?.groups.find((g) => g.id === active && !g.hidden);
  const statusKey = ["collection-subscriptions", library, active, current?.missing];
  const status = useQuery({
    queryKey: statusKey,
    enabled: target !== null && !!current?.missing,
    queryFn: () =>
      subscriptionRequest<Progress>("collection", { libraryId: library, groupId: active }),
    retry: false,
    refetchInterval: busy ? false : 15000,
    gcTime: 0,
  });
  const remaining = missingKeys(current?.items ?? [], status.data?.states);
  async function fill(keys: string[]) {
    if (busy || !keys.length) return;
    setBusy(true);
    notify(undefined);
    try {
      await client.cancelQueries({ queryKey: statusKey });
      const result = await subscriptionRequest<Progress>("collection", {
        libraryId: library,
        groupId: active,
        keys,
      });
      client.setQueryData(statusKey, result);
      void client.invalidateQueries({ queryKey: ["subscriptions"] });
      const failures = current?.items
        .filter((f) => result.failed.includes(f.key))
        .map((f) => f.title)
        .join("、");
      notify({
        ok: !failures,
        text:
          `新增 ${result.added} 部订阅。` +
          (failures ? "未能订阅「" + failures + "」，请重试或检查已有订阅。" : ""),
      });
    } catch (e) {
      notify({ ok: false, text: e instanceof Error ? e.message : "订阅失败，请重试。" });
      void status.refetch();
    } finally {
      void query.refetch();
      setBusy(false);
    }
  }
  const items = selection.map((i) => i.id);
  async function change(action: string, fields: Record<string, unknown>) {
    setBusy(true);
    notify(undefined);
    try {
      const res = await postJson(endpoint, { action, revision: report?.revision, ...fields });
      if (!res.ok) notify({ ok: false, text: "未保存，请核对最新合集和所选影片后重试。" });
      else if (action === "create") setTitle("");
      else if (action === "display") sets.setMerge(undefined);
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
          expand(report?.collapsed ? "" : (report?.groups.find((g) => !g.hidden)?.id ?? ""));
          setTarget("");
        }}
      >
        电影合集
      </Button>
      <Drawer
        opened={target !== null}
        onClose={() => {
          if (!busy) {
            edit(false);
            setTarget(null);
            notify(undefined);
          }
        }}
        title={
          target ? (
            <Button
              variant="subtle"
              size="compact-sm"
              leftSection={<ChevronLeft size={16} />}
              disabled={busy}
              onClick={() => {
                setTarget("");
                expand("");
                edit(false);
                notify(undefined);
              }}
            >
              全部合集
            </Button>
          ) : (
            "电影合集"
          )
        }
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
              {!target && (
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
                    onClick={() => {
                      expand(
                        report.collapsed ? (report.groups.find((g) => !g.hidden)?.id ?? "") : "",
                      );
                      void change("display", { collapsed: !report.collapsed });
                    }}
                  >
                    {report.collapsed ? "展开各部影片" : "合并展示系列"}
                  </Button>
                </Group>
              )}
              {!target && !!items.length && (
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
              {target && !current && <Notice>该合集已拆分或移除。</Notice>}
              {report.groups
                .filter((g) => !target || target === g.id)
                .map((g) => {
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
                    <details className="movieSet" key={id + report.collapsed} open={active === id}>
                      <summary
                        onClick={(e) => {
                          e.preventDefault();
                          if (!busy) {
                            if (target) setTarget("");
                            expand(active === id ? "" : id);
                            notify(undefined);
                          }
                        }}
                      >
                        {artwork(g.poster || g.items[0]?.poster || "")}
                        <span>
                          <strong>{g.title}</strong>
                          <small>
                            已收录 {g.owned} 部 · 缺失 {g.missing} 部
                          </small>
                        </span>
                      </summary>
                      {g.summary && <p className="setSummary">{g.summary}</p>}
                      {active === id &&
                        !!g.missing &&
                        (status.isError ||
                          status.isPending ||
                          !remaining.length ||
                          status.data?.preview ||
                          !status.data?.live) && (
                          <div className="setFill">
                            {status.isError ? (
                              <Notice
                                kind="error"
                                action={{ label: "重试", onClick: () => void status.refetch() }}
                              >
                                {status.error.message}
                              </Notice>
                            ) : status.isPending ? (
                              <Text size="sm">正在核对订阅…</Text>
                            ) : (
                              <>
                                {!remaining.length && (
                                  <Text c="dimmed" size="sm">
                                    暂无可新增的订阅
                                  </Text>
                                )}
                                {status.data.preview ? (
                                  <Notice>当前为模拟模式，不会下载。</Notice>
                                ) : (
                                  !status.data.live && (
                                    <Notice>自动调度已暂停，恢复后才会下载。</Notice>
                                  )
                                )}
                              </>
                            )}
                          </div>
                        )}
                      <div className="setTools" role="group" aria-label="合集操作">
                        <Button
                          className="setTool"
                          size="compact-sm"
                          variant="subtle"
                          aria-label="按当前顺序保存播放列表"
                          title="按当前顺序保存播放列表"
                          disabled={busy || !g.items.some(selected)}
                          onClick={() => save(g)}
                        >
                          <ListMusic size={17} aria-hidden />
                          <span>保存播放列表</span>
                        </Button>
                        {active === id && !status.isError && !!remaining.length && (
                          <div className="setRefill" role="group" aria-label="补齐缺失作品">
                            <Button
                              variant="subtle"
                              size="compact-sm"
                              disabled={busy}
                              aria-label={`一键补齐缺失作品（${remaining.length}）`}
                              title={`订阅全部 ${remaining.length} 部缺失影片`}
                              onClick={() => fill(remaining)}
                            >
                              补齐 {remaining.length} 部
                            </Button>
                            <Menu position="bottom-end" shadow="md" width="min(320px, 90vw)">
                              <Menu.Target>
                                <Button
                                  variant="subtle"
                                  size="compact-sm"
                                  disabled={busy}
                                  aria-label="选择单片订阅"
                                  rightSection={<ChevronDown size={14} aria-hidden />}
                                >
                                  选片
                                </Button>
                              </Menu.Target>
                              <Menu.Dropdown className="setPicker">
                                <Menu.Label>选择一部订阅</Menu.Label>
                                {g.items
                                  .filter((f) => remaining.includes(f.key))
                                  .map((f) => (
                                    <Menu.Item
                                      key={f.key}
                                      aria-label={"订阅 " + f.title}
                                      disabled={busy}
                                      onClick={() => fill([f.key])}
                                      leftSection={artwork(f.poster)}
                                    >
                                      <strong>{f.title}</strong>
                                      <Text size="xs" c="dimmed">
                                        {f.date}
                                      </Text>
                                    </Menu.Item>
                                  ))}
                              </Menu.Dropdown>
                            </Menu>
                          </div>
                        )}
                        {!!items.length && (
                          <Button
                            className="setTool"
                            aria-label="加入所选影片"
                            title="加入所选影片"
                            size="compact-sm"
                            variant="subtle"
                            disabled={busy}
                            onClick={() => change("add", { id, items })}
                          >
                            <ListPlus size={17} aria-hidden />
                            <span>加入所选影片</span>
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
                            {target && (
                              <Menu.Item onClick={() => edit(!editing)}>
                                {editing ? "完成调整" : "调整顺序与成员"}
                              </Menu.Item>
                            )}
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
                                      ? "已入库 · " + f.versions.length + " 个版本"
                                      : f.versions.length
                                        ? "暂不可播放"
                                        : f.future
                                          ? "未上映"
                                          : f.date
                                            ? (active === id && status.data?.states[f.key]) ||
                                              "缺失"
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
                              {(!target || editing) && (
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
                              )}
                            </li>
                          );
                        })}
                      </ol>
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
