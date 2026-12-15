import {
  Button,
  Checkbox,
  Drawer,
  Group,
  NativeSelect,
  Stack,
  Text,
  TextInput,
} from "@mantine/core";
import { useQuery } from "@tanstack/react-query";
import { useState } from "react";

const modes = [
  { value: "first", label: "首集保留" },
  { value: "off", label: "关闭" },
  { value: "manual", label: "手动跳过" },
  { value: "auto", label: "自动跳过" },
];
const names = { op: "片头", ed: "片尾", recap: "前情回顾", preview: "下集预告" };
const sources = { chapter: "文件章节", manual: "手动校正", external: "外部导入" };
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
  const query = useQuery({
    queryKey: ["segments", id],
    enabled: opened,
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
      !window.confirm("将相同时间范围应用到本季所有可用版本？已锁定的标记会保留。")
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
          action === "policy"
            ? "已保存作品设置"
            : "已更新 " + result.applied + " 个版本，跳过 " + result.skipped + " 个锁定标记。",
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
          <Stack key={data.generation}>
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
              播放器接入后生效。首集保留模式会完整播放每季第 1 集。外部标记仅提示手动跳过。
            </Text>
            <Text fw={600}>本集标记 · {data.duration.toFixed(2)} 秒</Text>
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
            <Text role="status">{notice}</Text>
          </Stack>
        )}
      </Drawer>
    </>
  );
}
