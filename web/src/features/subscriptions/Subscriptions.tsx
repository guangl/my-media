import { useState, useEffect } from "react";
import {
  Alert,
  Badge,
  Menu,
  Modal,
  SegmentedControl,
  UnstyledButton,
  ActionIcon,
  Button,
  Group,
  Paper,
  Progress,
  SimpleGrid,
  Stack,
  Text,
  TextInput,
} from "@mantine/core";
import { useMutation, useQuery } from "@tanstack/react-query";
import { subscriptionRequest } from "../../api/client";
import { StepSelect } from "../common/StepSelect";
import { Poster } from "../catalog/Works";
import { List, Cover } from "./List";
import {
  LayoutGrid,
  RefreshCw,
  ListChecks,
  Download,
  ScrollText,
  List as ListIcon,
  Ellipsis,
  Plus,
  ArrowLeft,
  Film,
  Tv,
  BookOpen,
  BookImage,
  Music,
  Clapperboard,
  Check,
  Pause,
  Search,
} from "lucide-react";
import { Editor } from "./Editor";
import { labels, displayTitle, airSchedule, quarterTitle } from "./model";
import type { Kind, Show, Snapshot } from "./model";

export function Subscriptions() {
  const [kind, setKind] = useState<Kind | null>(null);
  const [tab, setTab] = useState("我的订阅");
  const [selecting, setSelecting] = useState(false);
  const [editor, setEditor] = useState<{ id: string; show: Show }>();

  const [cancelTag, setCancelTag] = useState<string>();
  const [notice, setNotice] = useState("");

  const [busy, setBusy] = useState(false);
  const query = useQuery({
    queryKey: ["subscriptions"],
    queryFn: () => subscriptionRequest<Snapshot>("state"),
    refetchInterval: tab === "下载任务" ? 10000 : false,
  });
  const data = query.data;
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
    void run(action, body).catch(() => undefined);
  }
  if (!data)
    return (
      <main>
        <h1>订阅</h1>
        <Alert>{query.error?.message || "正在连接订阅服务"}</Alert>
        <Button onClick={() => void query.refetch()}>重新连接</Button>
      </main>
    );
  const jobs = Object.values(data.jobs).sort((a, b) => b.at - a.at);
  return (
    <main>
      <div className="heading">
        <div>
          <h1>{kind ? labels[kind] : tab === "我的订阅" ? "订阅" : tab}</h1>
          {tab === "我的订阅" && (
            <p>
              {data.items.length} 部作品 · {data.items.filter((r) => r.enabled).length} 项启用
              {data.preview ? " · 仅模拟" : !data.live ? " · 调度暂停" : ""}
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
                <ActionIcon size={44} variant="subtle" color="var(--blue)" aria-label="更多操作">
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
        {notice && <Alert>{notice}</Alert>}
        {tab === "我的订阅" && (
          <List
            items={data.items}
            selecting={selecting}
            closeSelection={() => setSelecting(false)}
            open={(id) => setEditor({ id, show: data.shows[id] })}
            toggle={(keys, enabled) => send("toggle", { keys, enabled })}
          />
        )}
        {tab === "添加订阅" &&
          (kind ? (
            <WorkSearch key={kind} kind={kind} data={data} refresh={() => query.refetch()} />
          ) : (
            <MediaTypes data={data} choose={setKind} />
          ))}
        {tab === "下载任务" && (
          <Paper p="md" withBorder>
            <Stack gap="xs">
              <Group gap="xs">
                <Text fw={600}>
                  qBittorrent{data.downloader?.connected && " " + data.downloader.version}
                </Text>
                <Badge variant="light" color={data.downloader?.connected ? "teal" : "gray"}>
                  {data.downloader?.connected ? "已连接" : data.downloader ? "连接失败" : "未配置"}
                </Badge>
                {data.downloader?.connected && (
                  <Text size="sm">
                    共 {data.downloader.total} 个任务 · 下载中 {data.downloader.downloading} 个
                  </Text>
                )}
              </Group>
              <Text size="sm" c="var(--muted)">
                {data.preview
                  ? "验收模式仅查看下载器状态，不会提交或更改任务。"
                  : "仅管理由片屿订阅提交的任务。"}
              </Text>
            </Stack>
          </Paper>
        )}
        {tab === "下载任务" && <TorrentDownload />}
        {tab === "下载任务" &&
          (jobs.length ? (
            jobs.map((j) => (
              <Paper withBorder p="md" key={j.tag}>
                <Text>{j.title}</Text>
                <Progress value={100 * j.progress} />
                <Text>
                  {j.state} · {Math.round(j.progress * 100)}% ·{" "}
                  {((j.speed || 0) / 1048576).toFixed(1)} MB/s {j.error || j.path}
                </Text>
                {!["完成", "取消"].includes(j.state) && (
                  <Group>
                    {[
                      ["stop", "暂停"],
                      ["startTask", "继续"],
                      ["retry", "重试整理"],
                      ["deleteTask", "取消并跳过"],
                    ].map(([a, l]) => (
                      <Button
                        key={a}
                        onClick={() => {
                          if (a === "deleteTask") setCancelTag(j.tag);
                          else send(a, { tag: j.tag });
                        }}
                      >
                        {l}
                      </Button>
                    ))}
                  </Group>
                )}
              </Paper>
            ))
          ) : (
            <Text>暂无片屿订阅任务</Text>
          ))}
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
        <Modal
          opened={!!cancelTag}
          title="取消下载任务"
          centered
          onClose={() => setCancelTag(undefined)}
        >
          <Stack>
            <Text>取消任务并跳过该集？</Text>
            <Group justify="end">
              <Button variant="default" onClick={() => setCancelTag(undefined)}>
                返回
              </Button>
              <Button
                onClick={() => {
                  send("deleteTask", { tag: cancelTag });
                  setCancelTag(undefined);
                }}
              >
                取消并跳过
              </Button>
            </Group>
          </Stack>
        </Modal>
        {editor && (
          <Editor
            id={editor.id}
            initial={editor.show}
            close={() => setEditor(undefined)}
            run={run}
            data={data}
          />
        )}
      </Stack>
    </main>
  );
}

const icons = {
  anime: Clapperboard,
  movie: Film,
  series: Tv,
  novel: BookOpen,
  comic: BookImage,
  music: Music,
};
function MediaTypes({ data, choose }: { data: Snapshot; choose: (k: Kind) => void }) {
  return (
    <Paper component="section" className="panel" withBorder>
      <h2>选择媒体类型</h2>
      <div className="subTypes">
        {(Object.keys(labels) as Kind[]).map((kind) => {
          const Icon = icons[kind],
            available = data.kinds.includes(kind);
          return (
            <UnstyledButton
              key={kind}
              type="button"
              disabled={!available}
              onClick={() => choose(kind)}
            >
              <Icon size={32} strokeWidth={1.65} aria-hidden />
              <strong>{labels[kind]}</strong>
              <small>{available ? "" : "暂未接入"}</small>
            </UnstyledButton>
          );
        })}
      </div>
    </Paper>
  );
}

function WorkSearch({
  kind,
  data,
  refresh,
}: {
  kind: Kind;
  data: Snapshot;
  refresh: () => Promise<unknown>;
}) {
  const [day, setDay] = useState(0);
  const [now, setNow] = useState(Date.now);
  const [offset, setOffset] = useState(0);
  const [wall, setWall] = useState(false);
  const schedule = airSchedule(now);
  useEffect(() => {
    const id = setInterval(() => setNow(Date.now()), 15000);
    return () => clearInterval(id);
  }, []);
  function chooseSeason(n: number) {
    setOffset(n);
    setDay(0);
  }
  const season = schedule.quarter + offset;
  const selected = schedule.days[day];

  const [input, setInput] = useState("");
  const [q, setQ] = useState("");
  const calendar = kind === "anime" && !q;
  const grid = calendar && (wall || offset !== 0);
  const timed = calendar && !wall;
  const results = useQuery({
    queryKey: ["subscription-search", kind, q, grid ? season : timed ? schedule.date : null],
    queryFn: () =>
      subscriptionRequest<Show[]>("discover", { kind, q, ...(grid ? { season } : {}) }),
    enabled: calendar || !!q,
    staleTime: 300000,
  });
  const findSubscription = (show: Show) =>
    Object.entries(data.shows).find(([, v]) => v.kind === kind && v.bgm === show.bgm);
  const subscribe = useMutation({
    mutationFn: ({ show, key }: { show: Show; key?: string }) =>
      key ? subscriptionRequest("delete", { key }) : subscriptionRequest("save", { show }),
    onSuccess: async () => {
      await refresh();
    },
  });
  function toggle(show: Show) {
    const key = findSubscription(show)?.[0];
    subscribe.mutate({ show, key });
  }
  const rows = timed
    ? results.data
        ?.filter((s) => s.day === selected.weekday)
        .sort((a, b) => (a.airTime ?? "99").localeCompare(b.airTime ?? "99"))
    : results.data;
  const playing = rows ?? [];
  const next = playing.find((s) => s.airTime && (day !== 0 || s.airTime > schedule.clock));
  const existingNext =
    next && Object.values(data.shows).some((s) => s.bgm === next.bgm && s.kind === kind);
  const seasons = ["上一季", "当季", "下一季"];

  return (
    <Paper component="section" className="panel" withBorder>
      <Stack>
        <form
          onSubmit={(e) => {
            e.preventDefault();
            setQ(input.trim());
          }}
        >
          <Group gap="xs" wrap="nowrap">
            <TextInput
              style={{ flex: 1, minWidth: 0 }}
              aria-label="作品名称"
              leftSection={<Search size={16} />}
              placeholder={"搜索" + labels[kind]}
              value={input}
              onChange={(e) => {
                setInput(e.currentTarget.value);
                if (!e.currentTarget.value.trim()) setQ("");
              }}
            />
            <Button type="submit">搜索</Button>
          </Group>
        </form>
        <div className="airToolbar">
          <div className="airHeading">
            <h2>
              {calendar
                ? wall
                  ? "季度新番"
                  : day === 0 && !offset
                    ? "今日放送"
                    : "放送安排"
                : "搜索结果"}
            </h2>
            {calendar && (
              <span>
                {timed && (offset ? "" : selected.date + " ") + selected.label + " · "}
                {results.data ? playing.length + " 部" : "加载中"}
              </span>
            )}
          </div>
          {calendar ? (
            <div className="airTools">
              <StepSelect
                label="选择季度"
                previousLabel="上一季"
                nextLabel="下一季"
                index={offset + 1}
                options={seasons.map(
                  (name, i) => quarterTitle(schedule.quarter + i - 1) + " · " + name,
                )}
                onChange={(index) => chooseSeason(index - 1)}
              />
              <SegmentedControl
                aria-label="日历视图"
                value={wall ? "wall" : "schedule"}
                onChange={(v) => setWall(v === "wall")}
                data={[
                  {
                    value: "schedule",
                    label: (
                      <Group gap={6} wrap="nowrap">
                        <ListIcon size={16} />
                        时间表
                      </Group>
                    ),
                  },
                  {
                    value: "wall",
                    label: (
                      <Group gap={6} wrap="nowrap">
                        <LayoutGrid size={16} />
                        海报墙
                      </Group>
                    ),
                  },
                ]}
              />
            </div>
          ) : (
            <Button
              variant="subtle"
              size="compact-sm"
              onClick={() => {
                setInput("");
                setQ("");
              }}
            >
              返回日历
            </Button>
          )}
        </div>
        {timed && (
          <>
            <div className="subDays">
              {schedule.days.map((d, i) => (
                <UnstyledButton
                  type="button"
                  key={d.date}
                  aria-label={d.label}
                  title={offset ? d.label : d.date + " " + d.label}
                  aria-pressed={day === i}
                  onClick={() => setDay(i)}
                >
                  {!offset && <strong>{d.date.slice(3)}</strong>}
                  <span>{i === 0 && !offset ? "今天" : d.label}</span>
                  <small>
                    {results.data
                      ? results.data.filter((s) => s.day === d.weekday).length + " 部"
                      : "—"}
                  </small>
                </UnstyledButton>
              ))}
            </div>
            {offset === 0 && playing.length > 0 && (
              <AirProgress
                rows={playing}
                clock={schedule.clock}
                today={day === 0}
                next={next}
                action={
                  next && (
                    <Button
                      variant="light"
                      size="compact-sm"
                      disabled={subscribe.isPending}
                      onClick={() => toggle(next)}
                    >
                      {existingNext ? "取消订阅" : "订阅"}
                    </Button>
                  )
                }
              />
            )}
          </>
        )}
        {results.isFetching && <Text c="dimmed">正在加载…</Text>}
        {results.error && <Alert>{results.error.message}</Alert>}
        {subscribe.error && <Alert>{subscribe.error.message}</Alert>}
        {rows?.length === 0 && <Text>没有匹配的作品</Text>}
        <SimpleGrid
          className={calendar ? "mediaGrid workGrid subCalendar" : undefined}
          cols={{ base: 1, sm: 2, lg: 3 }}
          spacing="xs"
        >
          {rows?.map((s) => {
            const existing = findSubscription(s);
            const show = { ...s, kind };
            const title = displayTitle(s.title);
            const action = (existing ? "取消订阅 " : "订阅 ") + title;
            const busy = subscribe.isPending && subscribe.variables.show.bgm === s.bgm;
            if (!calendar)
              return (
                <div className="subResult" key={s.bgm}>
                  <UnstyledButton
                    className="subWork"
                    type="button"
                    disabled={subscribe.isPending}
                    onClick={() => toggle(show)}
                  >
                    <Cover image={s.image} />
                    <strong>{title}</strong>
                  </UnstyledButton>
                  <Button
                    variant="subtle"
                    size="compact-sm"
                    aria-label={action}
                    disabled={subscribe.isPending}
                    loading={busy}
                    onClick={() => toggle(show)}
                  >
                    {existing ? "取消订阅" : "订阅"}
                  </Button>
                </div>
              );

            const time = s.airTime
              ? (wall && s.day ? "周" + "一二三四五六日"[s.day - 1] + " " : "") + s.airTime
              : "待公布";
            return (
              <div className="subResult calendarTile" key={s.bgm}>
                <UnstyledButton
                  className="workCard"
                  type="button"
                  aria-pressed={!!existing}
                  aria-label={action}
                  title={action}
                  disabled={subscribe.isPending}
                  onClick={() => toggle(show)}
                >
                  <span className="airArt">
                    <CalendarCover key={show.poster || show.image} show={show} />
                    <span className="airSticker">{time}</span>
                    <span className="subMark" aria-hidden>
                      {busy ? (
                        "…"
                      ) : existing ? (
                        existing[1].enabled ? (
                          <Check size={19} />
                        ) : (
                          <Pause size={17} />
                        )
                      ) : (
                        <Plus size={19} />
                      )}
                    </span>
                  </span>
                  <span className="airDetails">
                    <strong title={title}>{title}</strong>
                    <small>
                      {s.episode
                        ? "第" + s.episode + "集"
                        : s.total
                          ? "共" + s.total + "集"
                          : "集数待定"}
                      {existing && !existing[1].enabled && " · 已暂停"}
                    </small>
                  </span>
                </UnstyledButton>
              </div>
            );
          })}
        </SimpleGrid>
      </Stack>
    </Paper>
  );
}

function CalendarCover({ show }: { show: Show }) {
  const [attempt, setAttempt] = useState(0);
  const sources = [show.poster, show.image].filter(
    (url, index, all) =>
      (url?.startsWith("https://lain.bgm.tv/") || url?.startsWith("https://r2.anibt.net/")) &&
      all.indexOf(url) === index,
  );
  const src = sources[attempt];
  return src ? (
    <Poster src={src} onError={() => setAttempt(attempt + 1)} />
  ) : (
    <span className="workPlaceholder" aria-hidden>
      {displayTitle(show.title).slice(0, 2)}
    </span>
  );
}

function AirProgress({
  rows,
  clock,
  today,
  next,
  action,
}: {
  rows: Show[];
  clock: string;
  today: boolean;
  next?: Show;
  action: React.ReactNode;
}) {
  const time = (t: string) => Number(t.slice(0, 2)) * 60 + Number(t.slice(3));
  const known = rows.flatMap((s) => (s.airTime ? [s.airTime] : []));
  const current = today ? time(clock) : 0;
  const start = Math.floor(current / 360) * 360;
  const end = start + 360;
  const played = known.filter((t) => today && t <= clock).length;
  const points = [...new Set(known)].filter((t) => time(t) >= start && time(t) < end);
  let lastLabel = -Infinity;
  const marked = new Set(
    points.filter((t) => {
      if (time(t) - lastLabel < 50) return false;
      lastLabel = time(t);
      return true;
    }),
  );
  const hour = (m: number) => String(m / 60).padStart(2, "0") + ":00";
  return (
    <div className="airProgress">
      <div>
        <small>北京时间</small>
        <time>{clock}</time>
        <small>
          已播 {played} · 待播 {known.length - played} · 时间未定 {rows.length - known.length}
        </small>
      </div>
      {today && (
        <div className="airTimeline">
          <small>
            {hour(start)} – {hour(end)}
          </small>
          <div>
            <i style={{ width: (current - start) / 3.6 + "%" }} />
            {points.map((t) => (
              <span
                key={t}
                title={t}
                data-label={marked.has(t) ? t : undefined}
                style={{ left: (time(t) - start) / 3.6 + "%" }}
                data-played={t <= clock}
              />
            ))}
            <strong style={{ left: (current - start) / 3.6 + "%" }} title={clock} />
          </div>
        </div>
      )}
      {next ? (
        <div className="airNext">
          {next.image && <img src={next.image} alt="" />}
          <div>
            <small>
              下一部 · {next.airTime}
              {today && " · " + (time(next.airTime!) - current) + " 分钟后"}
            </small>
            <strong>{displayTitle(next.title)}</strong>
            {next.episode && <small>第{next.episode}集</small>}
          </div>
          {action}
        </div>
      ) : (
        <small>{known.length ? "已公布的场次已播完" : "播出时间待公布"}</small>
      )}
    </div>
  );
}

function TorrentDownload() {
  const [source, setSource] = useState("");
  const [pending, setPending] = useState(false);
  const [error, setError] = useState("");
  async function download() {
    setPending(true);
    setError("");
    try {
      const result = await subscriptionRequest<{ name: string; content: string }>("torrent", {
        source: source.trim(),
      });
      const bytes = Uint8Array.from(atob(result.content), (c) => c.charCodeAt(0));
      const link = document.createElement("a");
      link.href = URL.createObjectURL(new Blob([bytes], { type: "application/x-bittorrent" }));
      link.download = result.name;
      link.click();
      setTimeout(() => URL.revokeObjectURL(link.href), 1000);
      setSource("");
    } catch (e) {
      setError(String(e));
    } finally {
      setPending(false);
    }
  }
  return (
    <form
      onSubmit={(event) => {
        event.preventDefault();
        void download();
      }}
    >
      <Stack gap="xs">
        <Text size="sm">
          支持 AniBT 番剧和其他类发布链接、发布编号或磁力链接。仅保存种子文件，磁力转换只向 AniBT
          提交哈希。
        </Text>
        <Group gap="xs">
          <TextInput
            flex={1}
            miw={160}
            aria-label="资源链接"
            placeholder="发布链接、编号或磁力链接"
            autoComplete="off"
            value={source}
            onChange={(event) => setSource(event.currentTarget.value)}
          />
          <Button type="submit" loading={pending} disabled={!source.trim()}>
            下载种子
          </Button>
        </Group>
        {error && <Alert color="red">{error}</Alert>}
      </Stack>
    </form>
  );
}
