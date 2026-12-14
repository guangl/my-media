import { SlidersHorizontal } from "lucide-react";
import { Button, Checkbox, Group, NativeSelect, Stack, Textarea, TextInput } from "@mantine/core";
import { useState } from "react";
import { api } from "../../api/client";
import { localOnly, providers } from "./options";
import type { ScanRulesRequest, ScanRulesResponse } from "../../gen/mymedia/v1/system_pb";
import { errorText } from "./errorText";

export function Rules({
  initial,
  refresh,
  kind,
}: {
  kind: string;
  initial: ScanRulesRequest;
  refresh: () => void;
}) {
  const [r, set] = useState(initial);
  const [preview, setPreview] = useState<ScanRulesResponse>();
  const [busy, setBusy] = useState(false);
  const [msg, note] = useState("");
  async function submit(action: string, after = "") {
    setBusy(true);
    note("");
    try {
      const res = await api.scanRules({ ...r, action, after }, { timeoutMs: 120000 });
      if (action === "preview") setPreview(res);
      else {
        setPreview(undefined);
        refresh();
        note("已保存，系统将按新规则核对目录。");
      }
    } catch (e) {
      note(errorText(e));
    } finally {
      setBusy(false);
    }
  }
  return (
    <section className="panel">
      <details>
        <summary>
          <SlidersHorizontal size={18} aria-hidden />
          来源、实时监听与扫描规则
        </summary>
        <fieldset disabled={busy}>
          <Stack mt="lg">
            {!localOnly(kind) && (
              <div className="pair">
                <NativeSelect
                  label="默认采集来源"
                  value={r.provider}
                  data={providers}
                  onChange={(e) => set({ ...r, provider: e.target.value })}
                />
                <TextInput
                  type="number"
                  min={0}
                  max={3650}
                  label="资料刷新间隔（天，0 为自动）"
                  value={r.refreshDays}
                  onChange={(e) => set({ ...r, refreshDays: Number(e.target.value) })}
                />
              </div>
            )}
            <Checkbox
              label="监听目录变化"
              checked={r.watch}
              onChange={(e) => set({ ...r, watch: e.target.checked })}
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
                  onChange={(e) => set({ ...r, [k]: e.target.value })}
                />
              ))}
              <TextInput
                type="number"
                min={0}
                label="最小大小（KiB）"
                value={r.minKib}
                onChange={(e) => set({ ...r, minKib: Number(e.target.value) })}
              />
              <TextInput
                type="number"
                min={0}
                disabled={kind === "novel" || kind === "comic"}
                label="最小时长（秒）"
                value={r.minSeconds}
                onChange={(e) => set({ ...r, minSeconds: Number(e.target.value) })}
              />
            </div>
            <Group>
              <Button variant="light" onClick={() => submit("preview")}>
                预览规则
              </Button>
              <Button color="cyan" onClick={() => submit("save")}>
                保存并核对
              </Button>
            </Group>
            {msg && <p role="status">{msg}</p>}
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
