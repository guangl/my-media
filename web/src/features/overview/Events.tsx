import { names } from "./eventLabels";
import { postJson, readJson } from "../../api/management";
import { useMemo, useRef, useState } from "react";
import { Button, Group, Select, TextInput } from "@mantine/core";
import { queryOptions, useQuery, useQueryClient } from "@tanstack/react-query";
import { Pause, Play, RotateCcw } from "lucide-react";
import type { ActionFeedback } from "../ui/Notice";
import { ActionNotice, Notice } from "../ui/Notice";
import { NumberStepper } from "../ui/NumberStepper";
import { SearchField } from "../ui/SearchField";
import { dateError, emptySearch, olderPage, ranges, timeWindow } from "./events/search";
import type { LogHistory } from "./events/search";

const levels = { info: "信息", warning: "警告", error: "错误" };
const states: Record<string, string> = {
  queued: "等待",
  running: "进行中",
  failed: "失败",
  cancelled: "已取消",
  paused: "暂停",
  completed: "完成",
  done: "完成",
  interrupted: "中断",
  stopped: "停止",
  copy: "复制",
  move: "移动",
  delete: "删除",
  link: "硬链接",
};
type Result = {
  days: number;
  mib: number;
  events: {
    id: number;
    subject: string;
    message: string;
    warning: boolean;
    created: string;
    category: string;
    level: keyof typeof levels;
  }[];
};

export function Events({ open }: { open: boolean }) {
  const [filters, setFilters] = useState(emptySearch);
  const [history, navigate] = useState<LogHistory>();
  const [paused, setPaused] = useState(false);
  function apply(changes: Partial<typeof emptySearch>) {
    setFilters({ ...filters, ...changes });
    if (history) setPaused(false);
    navigate(undefined);
  }
  const { category, level, q, from, until, minutes } = filters;
  const error = dateError(filters);
  const params = new URLSearchParams({
    q: Object.keys(states).find((key) => states[key] === q.trim()) ?? q.trim(),
    category,
    level,
  });
  if (!minutes && !error) {
    params.set("from", from ? new Date(from).toISOString() : "");
    params.set("until", until ? new Date(until).toISOString() : "");
  }
  return (
    <>
      <Group gap="sm" mb="sm">
        <Select
          flex="1 1 110px"
          label="日志类别"
          value={category}
          onChange={(next) => apply({ category: next ?? "" })}
          data={[
            { label: "全部", value: "" },
            ...Object.entries(names).map(([value, label]) => ({ value, label })),
          ]}
        />
        <Select
          flex="1 1 110px"
          label="日志级别"
          value={level}
          data={[
            { label: "全部", value: "" },
            ...Object.entries(levels).map(([value, label]) => ({ label, value })),
          ]}
          onChange={(next) => apply({ level: next ?? "" })}
        />
        <SearchField
          flex="2 1 210px"
          label="按事件或编号搜索"
          value={q}
          maxLength={100}
          onChange={(value) => apply({ q: value })}
        />
        {!minutes && (
          <>
            <TextInput
              flex="1 1 210px"
              type="datetime-local"
              label="起始时间"
              value={from}
              onChange={(e) => apply({ from: e.currentTarget.value })}
            />
            <TextInput
              flex="1 1 210px"
              type="datetime-local"
              label="结束时间（不含）"
              value={until}
              onChange={(e) => apply({ until: e.currentTarget.value })}
            />
          </>
        )}
      </Group>
      <div className="logRanges" role="group" aria-label="日志快捷筛选">
        {ranges.map(([value, label]) => (
          <Button
            key={value}
            aria-pressed={minutes === value}
            variant={minutes === value ? "light" : "default"}
            onClick={() => apply({ minutes: minutes === value ? 0 : value, from: "", until: "" })}
          >
            {label}
          </Button>
        ))}
        {minutes > 0 && (
          <Button variant="subtle" onClick={() => apply({ minutes: 0 })}>
            自定义时间
          </Button>
        )}
        <Button
          variant="subtle"
          leftSection={<RotateCcw size={15} aria-hidden />}
          disabled={!Object.values(filters).some(Boolean)}
          onClick={() => apply(emptySearch)}
        >
          重置筛选
        </Button>
      </div>
      {error && <Notice kind="error">{error}</Notice>}
      {open && !error && (
        <EventPage
          key={params.toString() + ":" + minutes + ":" + (history?.cursors.at(-1) ?? 0)}
          params={history?.params ?? params.toString()}
          minutes={history ? 0 : minutes}
          history={history}
          navigate={navigate}
          paused={paused}
          setPaused={setPaused}
        />
      )}
    </>
  );
}

type Snapshot = { page: Result; range: string };

export function eventQuery(url: string, before: number, paused = false, minutes = 0) {
  return queryOptions({
    queryKey: ["events", url, minutes],
    gcTime: 0,
    refetchOnWindowFocus: false,
    refetchOnReconnect: false,
    refetchInterval: !before && !paused ? 3000 : false,
    queryFn: async ({ signal }): Promise<Snapshot> => {
      const range = timeWindow(minutes);
      return { page: await readJson<Result>(url + range, { signal }), range };
    },
  });
}

function EventPage({
  params,
  minutes,
  history,
  navigate,
  paused,
  setPaused,
}: {
  params: string;
  minutes: number;
  history?: LogHistory;
  navigate: (history?: LogHistory) => void;
  paused: boolean;
  setPaused: (paused: boolean) => void;
}) {
  const [notice, notify] = useState<ActionFeedback>();
  const before = history?.cursors.at(-1) ?? 0;
  const url = "/manage/events?" + params + "&before=" + before;
  const client = useQueryClient();
  const options = eventQuery(url, before, paused, minutes);
  const events = useQuery(options);
  const list = useRef<HTMLDivElement>(null);
  // Keep at most one reading snapshot alongside the newest server page.
  const [reading, setReading] = useState<Snapshot>();
  const snapshot = reading ?? events.data;
  const data = snapshot?.page;
  const scope = params + (snapshot?.range ?? "");
  const cutoff = new URLSearchParams(scope).get("until");
  const older = data && olderPage(history, scope, data.events);
  // A fresh request could include rows that arrived since the last poll.
  const pageDownload = useMemo(
    () => data && "data:application/json;charset=utf-8," + encodeURIComponent(JSON.stringify(data)),
    [data],
  );

  function latest() {
    list.current?.scrollTo(0, 0);
    setReading(undefined);
    navigate(undefined);
    if (paused && !history) void events.refetch();
    setPaused(false);
  }

  function pause() {
    // Discard any in-flight poll, retaining the visible page even mid-scroll.
    void client.cancelQueries({ queryKey: options.queryKey, exact: true });
    setReading(snapshot);
    setPaused(true);
  }

  async function update(f: FormData) {
    try {
      const r = await postJson("/manage/events", {
        days: Number(f.get("days")),
        mib: Number(f.get("mib")),
      });
      if (!r.ok) throw new Error();
      await events.refetch();
      setReading(undefined);
      list.current?.scrollTo(0, 0);
      notify({ ok: true, text: "已保存并清理过期日志。" });
    } catch {
      notify({ ok: false, text: "保存失败，请检查保留天数和容量。" });
    }
  }
  return (
    <>
      {events.isError && (
        <Notice kind="error" action={{ label: "重试", onClick: () => void events.refetch() }}>
          无法读取日志
        </Notice>
      )}
      {data && (
        <>
          <Group justify="space-between" gap="xs" my="xs">
            <p role="status">
              {history
                ? "正在查看历史记录 · 第 " + history.cursors.length + " 页"
                : paused
                  ? "已暂停刷新"
                  : reading
                    ? reading.page === events.data?.page
                      ? "阅读中"
                      : "有更新，回到顶部查看"
                    : "每 3 秒刷新"}{" "}
              · 本页 {data.events.length} 条
              {cutoff && <small> · 截至 {new Date(cutoff).toLocaleString()}（不含）</small>}
            </p>
            {!history && (
              <Button
                variant="subtle"
                leftSection={
                  paused ? <Play size={15} aria-hidden /> : <Pause size={15} aria-hidden />
                }
                onClick={paused ? latest : pause}
              >
                {paused ? "恢复刷新" : "暂停刷新"}
              </Button>
            )}
          </Group>
          <div
            ref={list}
            role="region"
            aria-label="日志列表"
            tabIndex={0}
            style={{
              maxHeight: "50vh",
              overflowY: "auto",
              overflowAnchor: "none",
              overflowWrap: "anywhere",
            }}
            onScroll={(e) => {
              if (!history && !paused)
                setReading(e.currentTarget.scrollTop > 0 ? snapshot : undefined);
            }}
          >
            {!data.events.length && <p>{history ? "没有更早的日志。" : "没有符合条件的日志。"}</p>}
            {data.events.map((e) => (
              <p key={e.id} className={e.warning ? "warn" : undefined}>
                {new Date(e.created).toLocaleString()}　{levels[e.level]} ·{" "}
                {names[e.category] ?? e.category} ·{" "}
                {e.message
                  .split(" ")
                  .map((s) => states[s] ?? s)
                  .join(" ")}
                <br />
                <small>{e.subject}</small>
              </p>
            ))}
          </div>
        </>
      )}
      {(data || history) && (
        <Group justify="space-between" gap="xs" my="md">
          <Group gap={4} className="logPager" role="group" aria-label="日志翻页">
            <Button variant="subtle" disabled={!history && !reading && !paused} onClick={latest}>
              最新日志
            </Button>
            {history && (
              <Button
                variant="subtle"
                disabled={history.cursors.length <= 1}
                onClick={() => navigate({ ...history, cursors: history.cursors.slice(0, -1) })}
              >
                较新日志
              </Button>
            )}
            <Button variant="subtle" disabled={!older} onClick={() => navigate(older)}>
              更早日志
            </Button>
          </Group>
          {data && (
            <Group>
              <a download="片屿-日志.json" href={pageDownload}>
                导出本页
              </a>
              <a href={"/manage/events/export?" + scope} download="片屿-日志.ndjson">
                导出全部筛选结果
              </a>
            </Group>
          )}
        </Group>
      )}
      {data && (
        <>
          <form
            onSubmit={(e) => {
              e.preventDefault();
              void update(new FormData(e.currentTarget));
            }}
          >
            <Group align="end" maw={660} gap="sm" mb={notice ? "sm" : undefined}>
              <NumberStepper
                flex="1 1 140px"
                label="日志保留天数"
                name="days"
                defaultValue={data.days}
                required
                min={1}
                max={365}
              />
              <NumberStepper
                flex="1 1 140px"
                label="日志容量上限 (MiB)"
                name="mib"
                defaultValue={data.mib}
                required
                min={1}
                max={1024}
              />
              <Button type="submit">保存并清理超限日志</Button>
            </Group>
          </form>
          <ActionNotice result={notice} />
        </>
      )}
    </>
  );
}
