import { Button, TextInput, NumberInput, Select } from "@mantine/core";
import { Clock3 } from "lucide-react";
import type { Kind, Limit, WindowPlan, Change } from "./queue";

export function QueueSettings({
  expanded,
  kind,
  limit,
  plan,
  busy,
  save,
}: {
  expanded: boolean;
  kind: Kind;
  limit: Limit | undefined;
  plan: WindowPlan | undefined;
  busy: boolean;
  save: (change: Change) => void;
}) {
  return (
    <div id="queueSettings" hidden={!expanded}>
      <div className="jobOptions">
        {limit && (
          <>
            <Select
              label="任务间隔"
              value={String(limit.cooldown)}
              allowDeselect={false}
              disabled={busy}
              data={[...new Set([0, 30, 60, 300, 1800, 3600, limit.cooldown])].map((n) => ({
                value: String(n),
                label: n ? "间隔 " + n + " 秒" : "无额外间隔",
              }))}
              onChange={(next) => save({ ...limit, cooldown: Number(next ?? "") })}
            />
            {kind !== "file" && (
              <>
                <Select
                  allowDeselect={false}
                  label="播放期间"
                  disabled={busy}
                  value={limit.idle ? "idle" : "slow"}
                  data={[
                    { label: "仅空闲时执行", value: "idle" },
                    { label: "播放时降至一项", value: "slow" },
                  ]}
                  onChange={(next) => save({ ...limit, idle: (next ?? "") === "idle" })}
                />
                <Select
                  allowDeselect={false}
                  label="失败重试"
                  disabled={busy}
                  value={String(limit.retries)}
                  data={[0, 1, 2, 3, 4, 5].map((n) => ({
                    label: n ? "重试 " + n + " 次" : "不自动重试",
                    value: String(n),
                  }))}
                  onChange={(next) => save({ ...limit, retries: Number(next ?? "") })}
                />
                {limit.delay && !!limit.retries && (
                  <Select
                    allowDeselect={false}
                    label="重试间隔"
                    disabled={busy}
                    value={String(limit.delay)}
                    data={[...new Set([5, 30, 60, 300, 900, 1800, 3600, limit.delay])].map((n) => ({
                      label: n + " 秒后重试",
                      value: String(n),
                    }))}
                    onChange={(next) => save({ ...limit, delay: Number(next ?? "") })}
                  />
                )}
              </>
            )}
          </>
        )}
      </div>
      {plan && limit && (
        <form
          className="queueWindow"
          key={JSON.stringify([kind, plan.cron, plan.minutes])}
          onSubmit={(e) => {
            e.preventDefault();
            const data = new FormData(e.currentTarget);
            save({
              kind,
              revision: limit.revision,
              cron: String(data.get("cron") ?? "").trim(),
              minutes: Number(data.get("minutes")),
            });
          }}
        >
          <div className="windowTitle">
            <Clock3 size={16} />
            接单时段
            <span>
              北京时间
              {plan.cron && plan.due
                ? " · 下次 " +
                  new Date(plan.due).toLocaleString("zh-CN", { timeZone: "Asia/Shanghai" })
                : ""}
            </span>
          </div>
          <div className="windowFields">
            <TextInput
              name="cron"
              label="Cron 表达式"
              placeholder="留空表示全天接单"
              defaultValue={plan.cron}
              maxLength={120}
            />
            <NumberInput
              name="minutes"
              label="持续时间（分钟）"
              min={1}
              max={1440}
              allowDecimal={false}
              required
              defaultValue={plan.minutes}
              hideControls
            />
            <Button variant="light" type="submit" disabled={busy}>
              保存时段
            </Button>
          </div>
          <small>
            例如 0 2 * * * 表示每天 02:00 开始。时段只限制
            {kind === "file" ? "自动整理" : "新任务领取"}，进行中的任务会继续执行。
          </small>
        </form>
      )}
    </div>
  );
}
