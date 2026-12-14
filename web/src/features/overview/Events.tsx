import { useState } from "react";
import { Button, Checkbox, Group, NativeSelect, TextInput } from "@mantine/core";
import { useQuery } from "@tanstack/react-query";

const names = { scan: "扫描", files: "文件", metadata: "资料", playback: "播放" };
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
    category: keyof typeof names;
  }[];
};

export function Events() {
  const [open, expand] = useState(false);
  const [category, choose] = useState("");
  const [warnings, filter] = useState(false);
  const [q, search] = useState("");
  const [before, cursor] = useState(0);
  const [notice, notify] = useState("");
  const url =
    "/manage/events?" +
    new URLSearchParams({
      q: Object.keys(states).find((key) => states[key] === q.trim()) ?? q.trim(),
      category,
      warnings: String(warnings),
      before: String(before),
    });
  const events = useQuery({
    queryKey: ["events", url],
    enabled: open,
    refetchInterval: open && !before ? 3000 : false,
    queryFn: async ({ signal }): Promise<Result> => {
      const r = await fetch(url, { signal });
      if (!r.ok) throw new Error();
      return r.json();
    },
  });
  async function update(f: FormData) {
    try {
      const r = await fetch("/manage/events", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ days: Number(f.get("days")), mib: Number(f.get("mib")) }),
      });
      if (!r.ok) throw new Error();
      await events.refetch();
      notify("已保存并清理过期日志。");
    } catch {
      notify("保存失败，请检查保留天数和容量。");
    }
  }
  const data = events.data;
  return (
    <details onToggle={(e) => expand(e.currentTarget.open)}>
      <summary>运行日志</summary>
      <Group>
        <NativeSelect
          label="日志类别"
          value={category}
          onChange={(e) => {
            choose(e.currentTarget.value);
            cursor(0);
          }}
          data={[
            { label: "全部", value: "" },
            ...Object.entries(names).map(([value, label]) => ({ value, label })),
          ]}
        />
        <TextInput
          label="按事件或编号搜索"
          value={q}
          maxLength={100}
          onChange={(e) => {
            search(e.currentTarget.value);
            cursor(0);
          }}
        />
        <Checkbox
          label="只看告警"
          checked={warnings}
          onChange={(e) => {
            filter(e.currentTarget.checked);
            cursor(0);
          }}
        />
      </Group>
      {events.isError && <p role="alert">无法读取日志</p>}
      {data && (
        <>
          <p>
            {before ? "正在查看历史记录" : "每 3 秒刷新"} · 本页 {data.events.length} 条
          </p>
          {data.events.map((e) => (
            <p key={e.id} className={e.warning ? "warn" : undefined}>
              {new Date(e.created).toLocaleString()}　{names[e.category]} ·{" "}
              {e.message
                .split(" ")
                .map((s) => states[s] ?? s)
                .join(" ")}
              　<small>{e.subject}</small>
            </p>
          ))}
          <Group>
            <Button variant="subtle" disabled={!before} onClick={() => cursor(0)}>
              最新日志
            </Button>
            <Button
              variant="subtle"
              disabled={data.events.length < 100}
              onClick={() => cursor(data.events.at(-1)?.id ?? 0)}
            >
              更早日志
            </Button>
            <a download="MyMedia-日志.json" href={url}>
              导出本页
            </a>
          </Group>
          <form
            onSubmit={(e) => {
              e.preventDefault();
              void update(new FormData(e.currentTarget));
            }}
          >
            <Group align="end">
              <TextInput
                type="number"
                label="日志保留天数"
                name="days"
                defaultValue={data.days}
                required
                min={1}
                max={365}
              />
              <TextInput
                type="number"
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
          <p role="status">{notice}</p>
        </>
      )}
    </details>
  );
}
