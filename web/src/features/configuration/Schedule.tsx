import { CalendarClock } from "lucide-react";
import { useQuery } from "@tanstack/react-query";
import { Button, TextInput, Select, Group, Stack, Checkbox } from "@mantine/core";
import { useState } from "react";
import { api } from "../../api/client";
import type { Library } from "../../gen/mymedia/v1/system_pb";
import { useAction } from "../common/useAction";
import { ActionNotice } from "../ui/Notice";
import { ChoiceGroup } from "../ui/ChoiceGroup";
import "./schedule.css";

const days = ["MON", "TUE", "WED", "THU", "FRI", "SAT", "SUN"];
function parse(cron: string) {
  const parts = /^(\d{1,2}) (\d{1,2}) \* \* (\*|MON|TUE|WED|THU|FRI|SAT|SUN)$/.exec(cron);
  const mode = !cron ? "关闭" : !parts ? "自定义" : parts[3] === "*" ? "每天" : "每周";
  const time = parts ? parts[2].padStart(2, "0") + ":" + parts[1].padStart(2, "0") : "03:00";
  const day = mode === "每周" && parts ? parts[3] : "SUN";
  return {
    mode,
    time,
    day,
    summary:
      mode === "关闭"
        ? "未开启"
        : mode === "自定义"
          ? "自定义"
          : mode + (mode === "每周" ? "一二三四五六日"[days.indexOf(day)] : "") + " " + time,
  };
}
export function Schedule({ library: l, refresh }: { library: Library; refresh: () => void }) {
  const [custom, setCustom] = useState(l.cron || "0 3 * * *");
  const [plan, setPlan] = useState(parse(l.cron));
  const { mode, time, day } = plan;
  const [hour, minute] = time.split(":");
  const cron =
    mode === "关闭"
      ? ""
      : mode === "自定义"
        ? custom
        : Number(minute) + " " + Number(hour) + " * * " + (mode === "每天" ? "*" : day);

  const [idleOnly, setIdle] = useState(l.idleOnly);

  const [dependsOn, setParent] = useState("");
  const [open, setOpen] = useState(false);
  const { run, busy, feedback } = useAction();
  const tasks = useQuery({
    queryKey: ["options", l.id],
    queryFn: () => api.listTasks({}),
    enabled: open,
    staleTime: 0,
  });
  const parents = (tasks.data?.tasks ?? [])
    .filter((t) => t.library !== l.name && ["queued", "running", "paused"].includes(t.status))
    .map((t) => ({ value: t.id, label: t.library }));
  const selectedParent = parents.some((t) => t.value === dependsOn) ? dependsOn : "";
  return (
    <>
      <Button
        className="scheduleToggle"
        variant="subtle"
        aria-expanded={open}
        leftSection={<CalendarClock size={17} />}
        onClick={() => {
          if (!open) {
            setPlan(parse(l.cron));
            setCustom(l.cron || "0 3 * * *");
            setIdle(l.idleOnly);
          }
          setOpen(!open);
        }}
      >
        <span>扫描计划</span> · {parse(l.cron).summary}
      </Button>
      {open && (
        <Stack className="scheduleEdit" gap="md">
          <div className="scheduleFields">
            <div className="schedulePeriod">
              <span>扫描周期</span>
              <ChoiceGroup
                label="扫描周期"
                options={["关闭", "每天", "每周", "自定义"].map((value) => ({
                  value,
                  label: value,
                }))}
                value={mode}
                onChange={(mode) => setPlan({ ...plan, mode })}
              />
            </div>
            {mode === "每周" && (
              <Select
                label="星期"
                allowDeselect={false}
                data={days.map((value, i) => ({ value, label: "周" + "一二三四五六日"[i] }))}
                value={day}
                onChange={(day) => day && setPlan({ ...plan, day })}
              />
            )}
            {(mode === "每天" || mode === "每周") && (
              <TextInput
                type="time"
                label="北京时间"
                value={time}
                onChange={(e) => setPlan({ ...plan, time: e.target.value })}
              />
            )}
            {mode === "自定义" && (
              <TextInput
                label="Cron（北京时间）"
                placeholder="0 3 * * *"
                value={custom}
                onChange={(e) => setCustom(e.target.value)}
              />
            )}
          </div>
          {mode === "自定义" && (
            <small>从左到右填写分、时、日、月、星期。星期用 MON–SUN 或 *。</small>
          )}
          {mode !== "关闭" && (
            <Checkbox
              label="仅在没有其他扫描任务时启动"
              checked={idleOnly}
              onChange={(e) => setIdle(e.target.checked)}
            />
          )}
          <div className="scheduleFooter">
            <small>
              {l.nextScan && cron === l.cron
                ? "下次扫描 · " +
                  new Date(l.nextScan).toLocaleString("zh-CN", {
                    timeZone: "Asia/Shanghai",
                    month: "long",
                    day: "numeric",
                    hour: "2-digit",
                    minute: "2-digit",
                    hour12: false,
                  })
                : mode === "关闭"
                  ? "关闭后仍可手动扫描"
                  : "按北京时间执行"}
            </small>
            <Button
              disabled={
                busy ||
                (mode !== "关闭" && !cron.trim()) ||
                (["每天", "每周"].includes(mode) && !time)
              }
              onClick={() =>
                run(async () => {
                  const latest = (await api.listLibraries({})).libraries.find(
                    (row) => row.id === l.id,
                  );
                  if (!latest) return { error: "媒体库不存在" };
                  await api.updateLibrary({ id: l.id, cron, naming: latest.naming, idleOnly });
                  refresh();
                  return "扫描计划已保存";
                })
              }
            >
              保存计划
            </Button>
          </div>

          {parents.length > 0 && (
            <Select
              label="手动扫描的前置任务"
              value={selectedParent}
              onChange={(next) => setParent(next ?? "")}
              data={[{ value: "", label: "无" }, ...parents]}
            />
          )}
          {selectedParent && (
            <Group>
              <Button
                disabled={busy}
                onClick={() =>
                  run(async () => {
                    await api.manageTask({
                      action: "scan",
                      id: l.id,
                      dependsOn: selectedParent,
                    });
                    return "任务已提交";
                  })
                }
              >
                按条件扫描
              </Button>
            </Group>
          )}
          <ActionNotice result={feedback} />
        </Stack>
      )}
    </>
  );
}
