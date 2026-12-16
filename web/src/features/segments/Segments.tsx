import {
  Button,
  Checkbox,
  Drawer,
  Group,
  NativeSelect,
  Stack,
  Text,
  TextInput,
  Textarea,
} from "@mantine/core";
import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { z } from "zod";

const externalMarks = z
  .array(
    z
      .strictObject({
        episode: z.int().min(0).max(4294967295),
        kind: z.enum(["op", "ed", "recap", "preview"]),
        start: z.number().nonnegative(),
        end: z.number().positive(),
      })
      .refine((mark) => mark.end > mark.start),
  )
  .min(1)
  .max(4096);

const modes = [
  { value: "first", label: "首集保留" },
  { value: "off", label: "关闭" },
  { value: "manual", label: "手动跳过" },
  { value: "auto", label: "自动跳过" },
];
const names = { op: "片头", ed: "片尾", recap: "前情回顾", preview: "下集预告" };
const sources = {
  chapter: "文件章节",
  manual: "手动校正",
  external: "外部导入",
  fingerprint: "本地音频分析",
  introdb: "IntroDB",
  theintrodb: "TheIntroDB",
  community: "IntroDB + TheIntroDB",
};
const actions = { off: "保留", manual: "手动", auto: "自动" };
type Segment = {
  kind: keyof typeof names;
  start: number;
  end: number;
  locked: boolean;
  source: keyof typeof sources;
  action: keyof typeof actions;
};
type Report = {
  analysis: {
    status: "paused" | "cancelled" | "queued" | "running" | "done" | "failed";
    peer: string;
    candidates: Pick<Segment, "kind" | "start" | "end">[];
  } | null;
  series: string;
  season: string;
  episode: string;
  generation: number;
  revision: number;
  duration: number;
  opening: string;
  ending: string;
  segments: Segment[];
};

export function Segments({ id }: { id: string }) {
  const [opened, open] = useState(false);
  const [kind, select] = useState("op");
  const [notice, notify] = useState("");
  const [busy, wait] = useState(false);
  const path = "/manage/segments/" + id;
  const query = useQuery<Report>({
    queryKey: ["segments", id],
    enabled: opened,
    refetchInterval: (q) =>
      opened && ["queued", "running"].includes(q.state.data?.analysis?.status ?? "") ? 4000 : false,
    queryFn: async ({ signal }) => {
      const r = await fetch(path, { signal });
      if (!r.ok) throw new Error();
      return (await r.json()) as Report;
    },
  });
  const data = query.data;
  const mark = data?.segments.find((s) => s.kind === kind);
  async function save(action: string, fields: Record<string, unknown>) {
    if (!data || busy) return;
    if (
      fields.season &&
      !window.confirm(
        action === "analyze"
          ? "在空闲时分析本季各集的首尾音视频？仅生成候选，需逐集人工确认。"
          : action === "importSeason"
            ? `将 ${(fields.records as unknown[]).length} 条标记导入《${data.series}》第 ${data.season} 季？对应集号所有可用版本的同类标记都会更新，已锁定的标记会保留。`
            : "将相同时间范围应用到本季所有可用版本？已锁定的标记会保留。",
      )
    )
      return;
    wait(true);
    try {
      const r = await fetch(path, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          action,
          revision: data.revision,
          generation: data.generation,
          ...fields,
        }),
      });
      if (!r.ok) {
        notify(await r.text());
      } else {
        const result = (await r.json()) as { applied: number; skipped: number };
        notify(
          action === "analyze"
            ? `已加入 ${result.applied} 个音视频分析任务`
            : action === "policy"
              ? "已保存作品设置"
              : "已更新 " + result.applied + " 个标记，跳过 " + result.skipped + " 个锁定标记。",
        );
      }
      await query.refetch();
    } catch {
      notify("保存失败，请检查连接。");
    } finally {
      wait(false);
    }
  }
  return (
    <>
      <Button
        type="button"
        variant="light"
        onClick={() => {
          notify("");
          open(true);
        }}
      >
        片头片尾
      </Button>
      <Drawer
        title="片段与跳过设置"
        position="right"
        size="lg"
        opened={opened}
        onClose={() => open(false)}
      >
        {query.isError && <Text role="alert">无法读取剧集标记</Text>}
        {query.isLoading && <Text>正在读取标记…</Text>}
        {data && (
          <Stack key={id + ":" + data.revision + ":" + data.generation}>
            <Text fw={600}>整部作品的跳过模式</Text>
            <form
              onSubmit={(e) => {
                e.preventDefault();
                e.stopPropagation();
                const f = new FormData(e.currentTarget);
                void save("policy", { opening: f.get("opening"), ending: f.get("ending") });
              }}
            >
              <Group align="end">
                <NativeSelect
                  name="opening"
                  label="片头模式"
                  data={modes}
                  defaultValue={data.opening}
                />
                <NativeSelect
                  name="ending"
                  label="片尾模式"
                  data={modes}
                  defaultValue={data.ending}
                />
                <Button disabled={busy} type="submit">
                  保存作品设置
                </Button>
              </Group>
            </form>
            <Text size="sm" c="dimmed">
              下次在线播放时生效。首集保留模式会完整播放每季第 1 集。外部标记仅提示手动跳过。
            </Text>
            <Text fw={600}>
              {data.series} · 第 {data.season || "—"} 季第 {data.episode || "—"} 集 ·{" "}
              {data.duration.toFixed(2)} 秒
            </Text>
            {data.segments.map((s) => (
              <Group key={s.kind} justify="space-between">
                <Text>
                  {names[s.kind]}　{s.start} – {s.end} 秒
                </Text>
                <Text c="dimmed" size="sm">
                  {sources[s.source]} · {actions[s.action]}
                  {s.locked ? " · 已锁定" : ""}
                </Text>
              </Group>
            ))}
            {data.season && (
              <>
                <Group justify="space-between">
                  <Button
                    variant="light"
                    disabled={
                      busy ||
                      data.analysis?.status === "running" ||
                      data.analysis?.status === "queued"
                    }
                    onClick={() => save("analyze", { season: true })}
                  >
                    分析本季音视频
                  </Button>
                  {data.analysis && (
                    <Text size="sm">
                      {
                        {
                          queued: "等待空闲",
                          paused: "已暂停",
                          cancelled: "已取消",
                          running: "分析中",
                          done: "分析完成",
                          failed: "分析失败，请检查音轨或重试",
                        }[data.analysis.status]
                      }
                    </Text>
                  )}
                </Group>
                {data.analysis?.status === "done" && (
                  <Text size="sm" c="dimmed">
                    与第 {data.analysis.peer} 集比对，
                    {data.analysis.candidates.length
                      ? "请核对重复片段是否包含剧情或彩蛋。确认后按作品模式生效。"
                      : "未发现可靠的重复片段。"}
                  </Text>
                )}
                {data.analysis?.candidates.map((candidate) => {
                  const locked = data.segments.some((m) => m.kind === candidate.kind && m.locked);
                  return (
                    <Group key={candidate.kind} justify="space-between">
                      <Text>
                        {names[candidate.kind]}候选 · {candidate.start.toFixed(2)} –{" "}
                        {candidate.end.toFixed(2)} 秒
                      </Text>
                      <Button
                        disabled={busy || locked}
                        variant="default"
                        onClick={() => {
                          if (window.confirm("已核对时间，使用此候选替换本集标记并锁定？"))
                            void save("set", { ...candidate, locked: true });
                        }}
                      >
                        {locked ? "已锁定" : "确认并锁定"}
                      </Button>
                    </Group>
                  );
                })}
              </>
            )}
            <NativeSelect
              label="编辑片段"
              data={Object.entries(names).map(([value, label]) => ({ value, label }))}
              value={kind}
              onChange={(e) => select(e.currentTarget.value)}
            />
            {mark?.locked ? (
              <Button variant="default" disabled={busy} onClick={() => save("unlock", { kind })}>
                解锁此标记
              </Button>
            ) : (
              <>
                <form
                  key={kind}
                  onSubmit={(e) => {
                    e.preventDefault();
                    e.stopPropagation();
                    const f = new FormData(e.currentTarget);
                    void save("set", {
                      kind,
                      start: Number(f.get("start")),
                      end: Number(f.get("end")),
                      locked: f.has("locked"),
                      season: f.has("season"),
                    });
                  }}
                >
                  <Stack>
                    <Group grow>
                      {["start", "end"].map((field, i) => (
                        <TextInput
                          key={field}
                          type="number"
                          label={i ? "结束秒数" : "开始秒数"}
                          name={field}
                          min={0}
                          max={data.duration}
                          required
                          step="any"
                          defaultValue={i ? mark?.end : mark?.start}
                        />
                      ))}
                    </Group>
                    <Checkbox name="locked" label="锁定标记，防止覆盖" />
                    <Checkbox name="season" label="将相同时间应用到整季" />
                    <Group>
                      <Button disabled={busy} type="submit">
                        保存标记
                      </Button>
                      <Button
                        disabled={busy}
                        type="button"
                        variant="default"
                        onClick={() => save("reset", { kind })}
                      >
                        恢复文件章节
                      </Button>
                      {mark && (
                        <Button
                          variant="default"
                          disabled={busy}
                          type="button"
                          onClick={() => save("lock", { kind })}
                        >
                          锁定当前标记
                        </Button>
                      )}
                      {mark && (
                        <Button
                          disabled={busy}
                          type="button"
                          variant="subtle"
                          onClick={() => save("disable", { kind })}
                        >
                          停用此标记
                        </Button>
                      )}
                    </Group>
                  </Stack>
                </form>
              </>
            )}
            {data.season && (
              <details>
                <summary>从外部数据库导入本季标记</summary>
                <form
                  onSubmit={(e) => {
                    e.preventDefault();
                    e.stopPropagation();
                    const raw = new FormData(e.currentTarget).get("records");
                    try {
                      const records = externalMarks.parse(JSON.parse(String(raw)));
                      void save("importSeason", { season: true, records });
                    } catch {
                      notify(
                        "请检查 JSON。每项都需要整数集号、片段类别、开始和结束秒数，最多 4096 条。",
                      );
                    }
                  }}
                >
                  <Stack mt="xs">
                    <Textarea
                      name="records"
                      label="本季标记 JSON"
                      required
                      minRows={4}
                      description="粘贴以秒为单位的导出数组。类别可用 op（片头）、ed（片尾）、recap（前情回顾）和 preview（下集预告）。"
                      placeholder={'[{"episode":1,"kind":"op","start":20,"end":110}]'}
                    />
                    <Button type="submit" variant="light" disabled={busy}>
                      导入本季标记
                    </Button>
                  </Stack>
                </form>
              </details>
            )}
            <Text role="status">{notice}</Text>
          </Stack>
        )}
      </Drawer>
    </>
  );
}
