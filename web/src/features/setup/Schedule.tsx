import { useQuery } from "@tanstack/react-query";
import { Button, TextInput, NativeSelect, Group, Stack, Checkbox } from "@mantine/core";
import { useState } from "react";
import { api } from "../../api/client";
import type { Library } from "../../gen/mymedia/v1/system_pb";
import { useAction } from "./useAction";

export function Schedule({ library: l, refresh }: { library: Library; refresh: () => void }) {
  const [cron, setCron] = useState(l.cron);
  const [naming, setNaming] = useState(l.naming);
  const [idleOnly, setIdle] = useState(l.idleOnly);
  const [priority, setPriority] = useState("1");
  const [dependsOn, setParent] = useState("");
  const [open, setOpen] = useState(false);
  const { run, busy, feedback } = useAction();
  const tasks = useQuery({
    queryKey: ["options", l.id],
    queryFn: () => api.listTasks({}),
    enabled: open,
  });
  return (
    <>
      <details onToggle={(e) => setOpen(e.currentTarget.open)}>
        <summary>扫描计划与命名</summary>
        <Stack mt="md">
          <TextInput
            label="Cron（北京时间）"
            description="分 时 日 月 星期，星期用 MON–SUN 或 *。留空关闭。"
            placeholder="0 3 * * *"
            value={cron}
            onChange={(e) => setCron(e.target.value)}
          />
          {l.nextScan && <span>下次扫描 · {new Date(l.nextScan).toLocaleString("zh-CN")}</span>}
          <Checkbox
            label="定时任务仅在没有其他扫描时启动"
            checked={idleOnly}
            onChange={(e) => setIdle(e.target.checked)}
          />
          <TextInput
            label="命名模板"
            description="用 / 分隔目录和文件名，例如 {title} ({year})/S{season}/E{episode} {quality}。省略目录时按作品和季归档。默认保留字幕组和画质编码标签，写入 {group} 或 {tags} 可只保留指定项，{clean} 两项都不保留。扫描不会改名。"
            value={naming}
            onChange={(e) => setNaming(e.target.value)}
          />
          <Group>
            <Button
              color="cyan"
              variant="light"
              disabled={busy}
              onClick={() =>
                run(async () => {
                  await api.updateLibrary({ id: l.id, cron, naming, idleOnly });
                  refresh();
                  return "计划和命名模板已保存";
                })
              }
            >
              保存计划
            </Button>
          </Group>
          <div className="pair">
            <NativeSelect
              label="手动扫描的前置任务"
              value={dependsOn}
              onChange={(e) => setParent(e.target.value)}
              data={[
                { value: "", label: "无" },
                ...(tasks.data?.tasks ?? [])
                  .filter(
                    (t) =>
                      t.library !== l.name && ["queued", "running", "paused"].includes(t.status),
                  )
                  .map((t) => ({ value: t.id, label: t.library })),
              ]}
            />
            <TextInput
              type="number"
              min={-10}
              max={10}
              label="优先级（-10 至 10）"
              value={priority}
              onChange={(e) => setPriority(e.target.value)}
            />
          </div>
          <Group>
            <Button
              color="cyan"
              disabled={busy}
              onClick={() =>
                run(async () => {
                  await api.manageTask({
                    action: "scan",
                    id: l.id,
                    dependsOn,
                    priority: Number(priority),
                  });
                  return "任务已提交";
                })
              }
            >
              按条件扫描
            </Button>
          </Group>
          {feedback}
        </Stack>
      </details>
    </>
  );
}
