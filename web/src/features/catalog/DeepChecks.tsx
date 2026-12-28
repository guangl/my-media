import { postJson, readJson } from "../../api/management";
import { useId, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { Button, Group, Input, Select, NumberInput, TextInput } from "@mantine/core";
import type { CatalogItem } from "../../gen/mymedia/v1/system_pb";
import { ValueSlider } from "../ui/ValueSlider";

function CpuLimit({ initial }: { initial: number }) {
  const [value, setValue] = useState<number | string>(initial);
  const id = useId();
  return (
    <Input.Wrapper
      id={id}
      label="每项深检 CPU 上限（%）"
      description="按单核平均用量限速，100 表示不限。新任务生效。"
      required
      w="21rem"
      maw="100%"
    >
      <ValueSlider
        label="调节深检 CPU 上限"
        unit="%"
        min={1}
        max={100}
        value={value === "" ? initial : Number(value)}
        onChange={setValue}
        readout={
          <NumberInput
            id={id}
            name="cpuPercent"
            min={1}
            max={100}
            allowDecimal={false}
            required
            w="5rem"
            value={value}
            onChange={setValue}
          />
        }
      />
    </Input.Wrapper>
  );
}

const labels = {
  paused: "已暂停",
  cancelled: "已取消",
  queued: "等待",
  running: "检查中",
  failed: "未能完成检查",
  done: "已检查",
};
type Result = {
  id: string;
  path: string;
  status: keyof typeof labels;
  due: string;
  stale: boolean;
  findings: { kind: string; at: number; offsetMs?: number; byteOffset?: number }[];
};
export function findingLocation(f: Result["findings"][number]): string {
  // Decoder progress is approximate when the demuxer skips corrupt packets.
  if (f.byteOffset !== undefined) return "字节偏移 " + f.byteOffset;
  if (f.offsetMs !== undefined)
    return "音轨" + (f.offsetMs > 0 ? "延后" : "提前") + Math.abs(f.offsetMs) + " 毫秒";
  return f.at.toFixed(1) + " 秒";
}

export function DeepChecks({
  library,
  item,
}: {
  library: string;
  item?: Pick<CatalogItem, "id" | "revision" | "path">;
}) {
  const [open, expand] = useState(false);
  const [delay, choose] = useState("0");
  const [notice, notify] = useState("");
  const base = "/manage/deep/" + library;
  const plan = useQuery({
    queryKey: ["deep-plan", library],
    enabled: open,
    refetchInterval: open ? 30000 : false,
    queryFn: async ({
      signal,
    }): Promise<{
      revision: number;
      rate: number;
      cpuPercent: number;
      mibPerSecond: number;
      cron: string;
      days: number;
      due: string | null;
    }> => {
      return readJson(base + "/schedule", { signal });
    },
  });
  const [saving, setSaving] = useState(false);
  async function update(form: FormData) {
    if (!plan.data) return;
    if (form.get("days") === "cron" && !String(form.get("cron")).trim()) {
      notify("请输入 Cron 表达式。");
      return;
    }
    setSaving(true);
    try {
      const r = await postJson(base + "/schedule", {
        revision: plan.data.revision,
        days: form.get("days") === "cron" ? 0 : Number(form.get("days")),
        cron: form.get("days") === "cron" ? String(form.get("cron")).trim() : "",
        cpuPercent: Number(form.get("cpuPercent")),
        mibPerSecond: Number(form.get("mibPerSecond")),
        rate: Number(form.get("rate")),
        delay: Number(form.get("delay")),
      });
      notify(r.ok ? "已保存深检计划。" : "未保存，请核对最新计划。");
      await plan.refetch();
      await checks.refetch();
    } catch {
      notify("深检计划保存失败。");
    } finally {
      setSaving(false);
    }
  }
  const checks = useQuery({
    queryKey: ["deep", library],
    enabled: open,
    refetchInterval: open ? 5000 : false,
    queryFn: async ({ signal }): Promise<Result[]> => {
      return readJson(base, { signal });
    },
  });
  async function schedule() {
    if (!item) return;
    try {
      const r = await postJson(base, {
        item: item.id,
        revision: Number(item.revision),
        delay: Number(delay),
      });
      if (!r.ok) throw new Error(await r.text());
      notify("已加入深检队列。");
      void checks.refetch();
    } catch (e) {
      notify(String(e));
    }
  }
  return (
    <details onToggle={(e) => expand(e.currentTarget.open)}>
      <summary>全片深检</summary>
      <p>
        解码主视频和全部音轨，仅标记可疑片段。播放时让出资源，空闲后从头重检。最多显示近期 100 条。
      </p>
      {plan.isError && <p role="alert">读取深检计划失败</p>}
      {plan.data && (
        <form
          key={plan.data.revision}
          onSubmit={(e) => {
            e.preventDefault();
            void update(new FormData(e.currentTarget));
          }}
        >
          <p>全库定时检查仅处理新增、变化和上次失败的影片。关闭计划会撤销尚未开始的自动任务。</p>
          {plan.data.due && <p>下次检查 {new Date(plan.data.due).toLocaleString()}</p>}
          <Group align="end">
            <Select
              label="全库深检周期"
              name="days"
              defaultValue={plan.data.cron ? "cron" : String(plan.data.days)}
              data={[
                { value: "0", label: "关闭" },
                { value: "1", label: "每天" },
                { value: "7", label: "每周" },
                { value: "cron", label: "自定义 Cron" },
              ]}
            />
            <TextInput
              label="自定义 Cron（北京时间）"
              name="cron"
              defaultValue={plan.data.cron}
              placeholder="0 3 * * SUN"
              maxLength={120}
            />
            <Select
              label="首次检查（每天或每周）"
              name="delay"
              defaultValue="60"
              data={[
                { value: "0", label: "空闲时" },
                { value: "60", label: "1 小时后" },
                { value: "360", label: "6 小时后" },
              ]}
            />
            <Select
              label="全库解码速率上限"
              name="rate"
              defaultValue={String(plan.data.rate)}
              data={[1, 2, 3].map((n) => ({ value: String(n), label: n + " 倍速" }))}
            />
            <CpuLimit initial={plan.data.cpuPercent ?? 100} />
            <NumberInput
              label="全库读取上限（MiB/s）"
              name="mibPerSecond"
              description="并发深检共享，0 不限。新任务生效。"
              min={0}
              max={1024}
              allowDecimal={false}
              required
              defaultValue={plan.data.mibPerSecond}
            />
            <Button type="submit" loading={saving}>
              保存深检计划
            </Button>
          </Group>
        </form>
      )}
      {item ? (
        <>
          <p>{item.path}</p>
          <Group align="end">
            <Select
              label="深检时间"
              data={[
                { value: "0", label: "空闲时" },
                { value: "60", label: "1 小时后" },
                { value: "360", label: "6 小时后" },
              ]}
              value={delay}
              onChange={(next) => choose(next ?? "")}
            />
            <Button variant="light" onClick={() => void schedule()}>
              提交深检
            </Button>
          </Group>
        </>
      ) : (
        <p>请勾选一个版本提交检查。</p>
      )}
      <p role="status">{notice}</p>
      {checks.isError && <p role="alert">读取深检结果失败</p>}
      {checks.data?.map((r) => (
        <article key={r.id}>
          <strong>{r.stale ? "文件已变化" : labels[r.status]}</strong> ·{" "}
          {new Date(r.due).toLocaleString()}
          <p>{r.path}</p>
          {!r.stale &&
            r.findings.map((f, i) => (
              <span key={i}>
                {f.kind} {findingLocation(f)}　
              </span>
            ))}
          {!r.stale && r.findings.length >= 500 && <p>仅保留前 500 个时间点</p>}
        </article>
      ))}
    </details>
  );
}
