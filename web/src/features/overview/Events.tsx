import { names } from "./eventLabels";
import { postJson, readJson } from "../../api/management";
import { useMemo, useRef, useState } from "react";
import { Button, Group, Select, TextInput } from "@mantine/core";
import { queryOptions, useQuery } from "@tanstack/react-query";
import type { ActionFeedback } from "../ui/Notice";
import { ActionNotice, Notice } from "../ui/Notice";
import { NumberStepper } from "../ui/NumberStepper";
import { SearchField } from "../ui/SearchField";
import { emptyFilters, olderPage, ranges, recentBounds } from "./eventLog/navigation";
import type { History } from "./eventLog/navigation";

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
type View = "live" | "paused" | History;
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
  const [filters, setFilters] = useState(emptyFilters);
  const [view, browse] = useState<View>("live");
  const { category, level, q, from, until, hours } = filters;
  const inverted = !!from && !!until && new Date(from) >= new Date(until);
  const params = new URLSearchParams({
    q: Object.keys(states).find((key) => states[key] === q.trim()) ?? q.trim(),
    category,
    level,
  });
  if (!hours) {
    params.set("from", from ? new Date(from).toISOString() : "");
    params.set("until", until ? new Date(until).toISOString() : "");
  }
  function change(next: Partial<typeof filters>) {
    setFilters({ ...filters, ...next });
    if (typeof view === "object") browse("live");
  }
  return (
    <>
      <Group gap="xs" mb="sm" role="group" aria-label="日志时间范围">
        {ranges.map((range) => (
          <Button
            key={range.hours}
            variant={hours === range.hours ? "light" : "default"}
            aria-pressed={hours === range.hours}
            onClick={() =>
              change({ hours: hours === range.hours ? 0 : range.hours, from: "", until: "" })
            }
          >
            {range.label}
          </Button>
        ))}
        {hours > 0 && (
          <Button variant="subtle" onClick={() => change({ hours: 0 })}>
            自定义时间
          </Button>
        )}
        <Button
          variant="subtle"
          disabled={!category && !level && !q && !hours && !from && !until}
          onClick={() => change(emptyFilters)}
        >
          清空筛选
        </Button>
      </Group>
      <Group gap="sm" mb="sm">
        <Select
          flex="1 1 110px"
          label="日志类别"
          value={category}
          onChange={(next) => change({ category: next ?? "" })}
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
          onChange={(next) => change({ level: next ?? "" })}
        />
        <SearchField
          flex="2 1 210px"
          label="按事件或编号搜索"
          value={q}
          maxLength={100}
          onChange={(value) => change({ q: value })}
        />
        {!hours && (
          <>
            <TextInput
              flex="1 1 210px"
              type="datetime-local"
              label="起始时间"
              value={from}
              onChange={(e) => change({ from: e.currentTarget.value })}
            />
            <TextInput
              flex="1 1 210px"
              type="datetime-local"
              label="结束时间（不含）"
              value={until}
              onChange={(e) => change({ until: e.currentTarget.value })}
            />
          </>
        )}
      </Group>
      {inverted && <Notice kind="error">结束时间需晚于起始时间。</Notice>}
      {open && !inverted && (
        <EventPage
          key={
            params.toString() +
            ":" +
            hours +
            ":" +
            (typeof view === "object" ? view.cursors.at(-1) : 0)
          }
          params={params.toString()}
          hours={hours}
          view={view}
          browse={browse}
        />
      )}
    </>
  );
}

export function eventQuery(url: string, before: number, paused = false, hours = 0) {
  return queryOptions({
    queryKey: ["events", url, hours],
    gcTime: 0,
    refetchOnWindowFocus: false,
    refetchOnReconnect: false,
    refetchInterval: !before && !paused ? 3000 : false,
    queryFn: async ({ signal }) => {
      const bounds = recentBounds(hours, Date.now());
      const page = await readJson<Result>(url + bounds, { signal });
      return { page, bounds };
    },
  });
}

function EventPage({
  params,
  hours,
  view,
  browse,
}: {
  params: string;
  hours: number;
  view: View;
  browse: (view: View) => void;
}) {
  const [notice, notify] = useState<ActionFeedback>();
  const history = typeof view === "object" ? view : undefined;
  const paused = view === "paused";
  const before = history?.cursors.at(-1) ?? 0;
  const url = "/manage/events?" + params + (history?.bounds ?? "") + "&before=" + before;
  const events = useQuery(eventQuery(url, before, paused, history ? 0 : hours));
  const list = useRef<HTMLDivElement>(null);
  // Keep at most one reading snapshot alongside the newest server page.
  const [reading, setReading] = useState<typeof events.data>();
  const snapshot = reading ?? events.data;
  const data = snapshot?.page;
  const bounds = history?.bounds ?? snapshot?.bounds ?? "";
  const cutoff = new URLSearchParams(bounds).get("until");
  const older = data && olderPage(history, bounds, data.events);
  const status = history
    ? "正在查看历史记录 · 第 " + history.cursors.length + " 页"
    : paused
      ? "已暂停刷新"
      : reading
        ? reading.page === events.data?.page
          ? "阅读中"
          : "有更新，回到顶部查看"
        : "每 3 秒刷新";
  // A fresh request could include rows that arrived since the last poll.
  const pageDownload = useMemo(
    () => data && "data:application/json;charset=utf-8," + encodeURIComponent(JSON.stringify(data)),
    [data],
  );
  function latest() {
    list.current?.scrollTo(0, 0);
    setReading(undefined);
    if (paused) void events.refetch();
    browse("live");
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
          <Group gap="xs" justify="space-between" mb="xs">
            <span>
              {status} · 本页 {data.events.length} 条
              {cutoff && <small> · 截至 {new Date(cutoff).toLocaleString()}（不含）</small>}
            </span>
            {!history && (
              <Button
                variant="default"
                onClick={() => {
                  if (paused) latest();
                  else {
                    setReading(snapshot);
                    browse("paused");
                  }
                }}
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
          <Group gap="xs" role="group" aria-label="日志翻页">
            <Button variant="subtle" disabled={!history && !reading && !paused} onClick={latest}>
              最新日志
            </Button>
            <Button
              variant="subtle"
              disabled={!history || history.cursors.length < 2}
              onClick={() =>
                history && browse({ ...history, cursors: history.cursors.slice(0, -1) })
              }
            >
              上一页
            </Button>
            <Button variant="subtle" disabled={!older} onClick={() => older && browse(older)}>
              更早日志
            </Button>
          </Group>
          {data && (
            <Group>
              <a download="片屿-日志.json" href={pageDownload}>
                导出本页
              </a>
              <a href={"/manage/events/export?" + params + bounds} download="片屿-日志.ndjson">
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
