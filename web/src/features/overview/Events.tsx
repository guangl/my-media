import { names } from "./eventLabels";
import { postJson, readJson } from "../../api/management";
import { useMemo, useRef, useState } from "react";
import { Button, Group, Select, TextInput } from "@mantine/core";
import { queryOptions, useQuery } from "@tanstack/react-query";
import type { ActionFeedback } from "../ui/Notice";
import { ActionNotice, Notice } from "../ui/Notice";
import { NumberStepper } from "../ui/NumberStepper";
import { SearchField } from "../ui/SearchField";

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
  const [category, choose] = useState("");
  const [level, filter] = useState("");
  const [from, setFrom] = useState("");
  const [until, setUntil] = useState("");
  const inverted = !!from && !!until && new Date(from) >= new Date(until);
  const [q, search] = useState("");
  const [before, cursor] = useState(0);
  const params = new URLSearchParams({
    q: Object.keys(states).find((key) => states[key] === q.trim()) ?? q.trim(),
    category,
    level,
    from: from ? new Date(from).toISOString() : "",
    until: until ? new Date(until).toISOString() : "",
  });
  return (
    <>
      <Group gap="sm" mb="sm">
        <Select
          flex="1 1 110px"
          label="日志类别"
          value={category}
          onChange={(next) => {
            choose(next ?? "");
            cursor(0);
          }}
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
          onChange={(next) => {
            filter(next ?? "");
            cursor(0);
          }}
        />
        <SearchField
          flex="2 1 210px"
          label="按事件或编号搜索"
          value={q}
          maxLength={100}
          onChange={(value) => {
            search(value);
            cursor(0);
          }}
        />
        <TextInput
          flex="1 1 210px"
          type="datetime-local"
          label="起始时间"
          value={from}
          onChange={(e) => {
            setFrom(e.currentTarget.value);
            cursor(0);
          }}
        />
        <TextInput
          flex="1 1 210px"
          type="datetime-local"
          label="结束时间（不含）"
          value={until}
          onChange={(e) => {
            setUntil(e.currentTarget.value);
            cursor(0);
          }}
        />
      </Group>
      {inverted && <Notice kind="error">结束时间需晚于起始时间。</Notice>}
      {open && !inverted && (
        <EventPage
          key={params.toString() + ":" + before}
          params={params}
          before={before}
          cursor={cursor}
        />
      )}
    </>
  );
}

export function eventQuery(url: string, before: number) {
  return queryOptions({
    queryKey: ["events", url],
    gcTime: 0,
    refetchOnWindowFocus: false,
    refetchOnReconnect: false,
    refetchInterval: !before ? 3000 : false,
    queryFn: async ({ signal }): Promise<Result> => {
      return readJson(url, { signal });
    },
  });
}

function EventPage({
  params,
  before,
  cursor,
}: {
  params: URLSearchParams;
  before: number;
  cursor: (id: number) => void;
}) {
  const [notice, notify] = useState<ActionFeedback>();
  const url = "/manage/events?" + params.toString() + "&before=" + before;
  const events = useQuery(eventQuery(url, before));
  const list = useRef<HTMLDivElement>(null);
  // Keep at most one reading snapshot alongside the newest server page.
  const [reading, setReading] = useState<Result>();
  const data = reading ?? events.data;
  // A fresh request could include rows that arrived since the last poll.
  const pageDownload = useMemo(
    () => data && "data:application/json;charset=utf-8," + encodeURIComponent(JSON.stringify(data)),
    [data],
  );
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
      {events.isError && <Notice kind="error">无法读取日志</Notice>}
      {data && (
        <>
          <p>
            {before
              ? "正在查看历史记录"
              : reading
                ? reading === events.data
                  ? "阅读中"
                  : "有更新，回到顶部查看"
                : "每 3 秒刷新"}{" "}
            · 本页 {data.events.length} 条
          </p>
          <div
            ref={list}
            role="region"
            aria-label="日志列表"
            tabIndex={0}
            style={{ maxHeight: "50vh", overflowY: "auto", overflowAnchor: "none" }}
            onScroll={(e) => {
              if (!before) setReading(e.currentTarget.scrollTop > 0 ? data : undefined);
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
          <Group justify="space-between" gap="xs" my="md">
            <Group gap="xs">
              <Button
                variant="subtle"
                disabled={!before && !reading}
                onClick={() => {
                  list.current?.scrollTo(0, 0);
                  setReading(undefined);
                  cursor(0);
                }}
              >
                最新日志
              </Button>
              <Button
                variant="subtle"
                disabled={data.events.length < 100}
                onClick={() => cursor(data.events.at(-1)?.id ?? 0)}
              >
                更早日志
              </Button>
            </Group>
            <Group>
              <a download="片屿-日志.json" href={pageDownload}>
                导出本页
              </a>
              <a href={"/manage/events/export?" + params.toString()} download="片屿-日志.ndjson">
                导出全部筛选结果
              </a>
            </Group>
          </Group>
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
