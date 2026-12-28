import { SlidersHorizontal } from "lucide-react";
import { Button, Checkbox, Group, Stack, Textarea } from "@mantine/core";
import { useState } from "react";
import { api } from "../../api/client";
import { localOnly } from "../libraries/options";
import { ActionNotice } from "../ui/Notice";
import { NumberStepper } from "../ui/NumberStepper";
import type { ActionFeedback } from "../ui/Notice";
import type { ScanRulesRequest, ScanRulesResponse } from "../../gen/mymedia/v1/system_pb";
import { errorText } from "./errorText";

// The scanner accepts unsigned 32-bit limits for both size and duration.
const maxLimit = 0xffff_ffff;

function limitError(value: string, max: number) {
  return value === "" || !Number.isInteger(+value) || +value < 0 || +value > max
    ? "请输入 0 到 " + max + " 之间的整数"
    : undefined;
}

export function Rules({
  initial,
  refresh,
  kind,
}: {
  kind: string;
  initial: ScanRulesRequest;
  refresh: () => void;
}) {
  const [r, setRules] = useState(() => ({
    ...initial,
    refreshDays: String(initial.refreshDays),
    minKib: String(initial.minKib),
    minSeconds: String(initial.minSeconds),
  }));
  const daysError = limitError(r.refreshDays, 3650);
  const sizeError = limitError(r.minKib, maxLimit);
  const durationError = limitError(r.minSeconds, maxLimit);
  const invalid = !!(daysError || sizeError || durationError);
  const [preview, setPreview] = useState<ScanRulesResponse>();
  const [busy, setBusy] = useState(false);
  const [msg, note] = useState<ActionFeedback>();
  function edit(changes: Partial<typeof r>) {
    setRules({ ...r, ...changes });
    note(undefined);
    setPreview(undefined);
  }
  async function submit(action: string, after = "") {
    setBusy(true);
    note(undefined);
    try {
      const res = await api.scanRules(
        {
          ...r,
          action,
          after,
          refreshDays: Number(r.refreshDays),
          minKib: Number(r.minKib),
          minSeconds: Number(r.minSeconds),
        },
        { timeoutMs: 120000 },
      );
      if (action === "preview") setPreview(res);
      else {
        setPreview(undefined);
        refresh();
        note({ ok: true, text: "已保存，系统将按新规则核对目录。" });
      }
    } catch (e) {
      note({ ok: false, text: errorText(e) });
    } finally {
      setBusy(false);
    }
  }
  return (
    <section className="panel">
      <details>
        <summary>
          <SlidersHorizontal size={18} aria-hidden />
          实时监听与扫描规则
        </summary>
        <fieldset disabled={busy}>
          <Stack mt="lg">
            {!localOnly(kind) && (
              <div className="pair">
                <NumberStepper
                  min={0}
                  max={3650}
                  label="资料刷新间隔（天，0 为自动）"
                  value={r.refreshDays}
                  onChange={(refreshDays) => edit({ refreshDays })}
                  error={daysError}
                />
              </div>
            )}
            <Checkbox
              label="监听目录变化"
              checked={r.watch}
              onChange={(e) => edit({ watch: e.target.checked })}
            />
            <div className="pair">
              {(["folders", "extensions", "globs", "patterns"] as const).map((k, i) => (
                <Textarea
                  autosize
                  minRows={2}
                  key={k}
                  label={["排除目录", "排除扩展名", "通配符", "正则表达式"][i]}
                  description="每行一条"
                  value={r[k]}
                  onChange={(e) => edit({ [k]: e.target.value })}
                />
              ))}
              <NumberStepper
                min={0}
                max={maxLimit}
                label="最小大小（KiB）"
                value={r.minKib}
                onChange={(minKib) => edit({ minKib })}
                error={sizeError}
              />
              <NumberStepper
                min={0}
                max={maxLimit}
                disabled={kind === "novel" || kind === "comic"}
                label="最小时长（秒）"
                value={r.minSeconds}
                onChange={(minSeconds) => edit({ minSeconds })}
                error={durationError}
              />
            </div>
            <Group>
              <Button variant="light" disabled={invalid} onClick={() => submit("preview")}>
                预览规则
              </Button>
              <Button disabled={invalid} onClick={() => submit("save")}>
                保存并核对
              </Button>
            </Group>
            <ActionNotice result={msg} />
            {preview && (
              <div>
                <h2>
                  纳入 {preview.included} · 排除 {preview.excluded}
                </h2>
                {preview.preview.map((i) => (
                  <p key={i.key}>
                    {i.value} · {i.key}
                  </p>
                ))}
                {preview.next && (
                  <Button onClick={() => submit("preview", preview.next)}>下一页</Button>
                )}
              </div>
            )}
          </Stack>
        </fieldset>
      </details>
    </section>
  );
}
