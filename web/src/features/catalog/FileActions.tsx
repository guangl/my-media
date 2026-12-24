import { fileOutcome } from "./fileOutcome";
import { DeepChecks } from "./DeepChecks";
import { useRef, useState } from "react";
import { Button, Drawer, Group, Select, TextInput } from "@mantine/core";
import type { CatalogItem, Library } from "../../gen/mymedia/v1/system_pb";

const labels = {
  extract: "提取轨道",
  copy: "复制",
  link: "建立硬链接",
  move: "移动",
  delete: "永久删除",
};
const states = { running: "执行中", done: "已完成", stopped: "已停止", interrupted: "中断" };
type Entry = { path: string; target?: string; track?: { convert_text?: boolean } };
type Job = {
  id: string;
  updated: string;
  status: keyof typeof states;
  action: keyof typeof labels;
  count: number;
  reversible: boolean;
  message: string;
  files: Entry[];
};
type Preview = {
  action: keyof typeof labels;
  token: string;
  bytes: number;
  reclaimable: number;
  exclusive?: boolean;
  files: (Entry & { links: number; bytes: number })[];
};
function paths(f: Entry) {
  return f.path + (f.target ? " → " + f.target : "");
}

export function FileActions({
  lib,
  selection,
  cleanup = false,
  onOpenChange,
  stream,
  done,
}: {
  lib: Library;
  selection: Pick<CatalogItem, "id" | "revision" | "path">[];
  cleanup?: boolean;
  stream?: number;
  onOpenChange?: (opened: boolean) => void;
  done: () => void;
}) {
  const [opened, open] = useState(false);
  const inFlight = useRef(false);
  const [busy, lock] = useState(false);
  const [action, choose] = useState("copy");
  const [scope, limit] = useState("version");
  const [root, dest] = useState("0");
  const [history, list] = useState<Job[]>([]);
  const [historyFailed, setHistoryFailed] = useState(false);
  const [plan, show] = useState<Preview>();
  const [phrase, type] = useState("");
  const [error, warn] = useState("");
  const [unconfirmed, track] = useState<string>();
  const [notice, tell] = useState("");
  const submitted = history.find((job) => job.id === unconfirmed);
  const missing = !!unconfirmed && !submitted;
  const running = history.some((job) => job.status === "running");
  const blocked = running || missing || historyFailed;
  const remove = plan?.action === "delete";
  const required = remove ? "确认永久删除" : "确认执行";
  const base = "/manage/files/" + lib.id;
  const pendingKey = "mymedia:pending:" + base;
  function forget(token: string) {
    // Another drawer or tab may already be tracking a different submission.
    if (localStorage.getItem(pendingKey) === token) localStorage.removeItem(pendingKey);
  }
  function acknowledge() {
    try {
      if (unconfirmed) forget(unconfirmed);
      track(undefined);
    } catch {
      warn("无法更新浏览器中的操作记录，请检查存储权限。");
    }
  }
  async function request(path: string, body?: object) {
    const response = await fetch(
      base + path,
      body
        ? {
            method: "POST",
            headers: { "Content-Type": "application/json" },
            body: JSON.stringify(body),
          }
        : {},
    );
    if (!response.ok) throw new Error((await response.text()) || "操作失败");
    return response.json();
  }
  async function run(path: string, body?: object) {
    // A second activation can arrive before React disables the button.
    const executing = path === "/execute";
    if (inFlight.current) return;
    if (executing) {
      if (blocked || !plan) return;
      try {
        // Persist before sending. Reloading can interrupt fetch before its catch runs.
        const pending = localStorage.getItem(pendingKey);
        if (pending) {
          track(pending);
          show(undefined);
          type("");
          warn("请先刷新记录，核对上次操作结果。");
          return;
        }
        localStorage.setItem(pendingKey, plan.token);
      } catch {
        warn("无法保存操作编号，未提交。请检查浏览器存储权限。");
        return;
      }
    }
    inFlight.current = true;
    lock(true);
    warn("");
    tell("");
    type("");
    show(undefined);
    try {
      if (body) {
        const result = await request(path, body);
        if (executing && plan) {
          try {
            forget(plan.token);
          } catch {
            warn("已执行，但未能清除本地操作编号。请刷新记录。");
          }
          track(undefined);
          done();
          tell("已处理 " + result.completed + " 个文件，媒体库将重新扫描。");
        } else show(result);
      }
    } catch (e) {
      if (executing && plan) {
        // The server may continue after a lost response. Clear stale selections
        // and reconcile this token with history, even on later manual refreshes.
        track(plan.token);
        done();
      }
      if (e instanceof TypeError) {
        warn("未收到服务器响应。");
      } else {
        warn(e instanceof Error ? e.message : "操作失败。");
      }
    }
    try {
      const jobs: Job[] = await request("");
      list(jobs);
      const pending = localStorage.getItem(pendingKey);
      if (pending) {
        track(pending);
        if (jobs.some((job) => job.id === pending && job.status !== "running")) forget(pending);
      } else if (!jobs.some((job) => job.id === unconfirmed)) {
        track(undefined);
      }
      setHistoryFailed(false);
    } catch {
      setHistoryFailed(true);
      warn((prev) => prev + " 无法读取操作记录，请刷新。执行前需先读取记录。");
    } finally {
      inFlight.current = false;
      lock(false);
    }
  }
  return (
    <>
      <Button
        variant="light"
        onClick={() => {
          open(true);
          onOpenChange?.(true);
          choose(stream !== undefined ? "extract" : cleanup ? "delete" : "copy");
          limit("version");
          dest("0");
          void run("");
        }}
      >
        {stream !== undefined ? "预览提取轨道" : cleanup ? "核对清理清单" : "文件操作"}
      </Button>
      <Drawer
        opened={opened}
        onClose={() => {
          if (!busy) {
            open(false);
            onOpenChange?.(false);
          }
        }}
        title="文件操作"
        size="lg"
        position="right"
      >
        <div className="inventory">
          {error && (
            <p role="alert" className="warn">
              {error}
            </p>
          )}
          {!busy && unconfirmed && (
            <p role="alert" className="warn">
              {fileOutcome(unconfirmed, history)}
            </p>
          )}
          {!busy && running && submitted?.status !== "running" && (
            <p role="alert" className="warn">
              另有文件操作正在执行，请稍后刷新记录。
            </p>
          )}
          {!busy && missing && !historyFailed && !running && !plan && (
            <Button variant="subtle" onClick={acknowledge}>
              已核对磁盘，解除本次操作的重试限制
            </Button>
          )}
          {notice && <p role="status">{notice}</p>}
          {plan ? (
            <>
              <h3>
                {labels[plan.action]} · {plan.files.length} 个文件
              </h3>
              <p>
                {plan.action === "extract" ? "源文件大小" : "总计"} {plan.bytes.toLocaleString()}{" "}
                字节
                {remove && " · 预计可释放 " + plan.reclaimable.toLocaleString() + " 字节"}
              </p>
              {remove && (
                <p>
                  {plan.exclusive
                    ? "已排除硬链接和报告的共享数据块，按独占空间估算。"
                    : "按分配空间和硬链接数估算，未核实共享数据块。"}
                  快照、稀疏文件或压缩可能影响实际释放量。
                </p>
              )}
              {plan.files.map((f) => (
                <article key={f.path}>
                  <p>{paths(f)}</p>
                  {f.track?.convert_text && (
                    <p>文本字幕将转为 SRT，可能丢失样式和定位。原轨道保留。</p>
                  )}
                  <small>
                    {f.bytes.toLocaleString()} 字节 · {f.links} 个硬链接
                  </small>
                </article>
              ))}
              <p>
                {remove ? "永久删除无法恢复。" : "不会覆盖已有文件。"}请逐项核对路径，预览 10
                分钟内有效。
              </p>
              <TextInput
                label={"请输入“" + required + "”"}
                value={phrase}
                onChange={(e) => type(e.currentTarget.value)}
              />
              <Group mt="md">
                <Button variant="default" disabled={busy} onClick={() => show(undefined)}>
                  取消预览
                </Button>
                <Button
                  color={remove ? "red" : undefined}
                  disabled={busy || blocked || phrase !== required}
                  onClick={() => void run("/execute", { token: plan.token, confirm: phrase })}
                >
                  执行{labels[plan.action]}
                </Button>
              </Group>
            </>
          ) : (
            <>
              {selection.length ? (
                <>
                  <h3>已选 {selection.length} 项</h3>
                  <Select
                    disabled={busy || cleanup || stream !== undefined}
                    label="操作方式"
                    value={action}
                    onChange={(next) => choose(next ?? "")}
                    data={Object.entries(labels)
                      .filter(([value]) => (value === "extract") === (stream !== undefined))
                      .map(([value, label]) => ({ value, label }))}
                  />
                  <Select
                    disabled={busy || cleanup || stream !== undefined}
                    label="操作范围"
                    value={scope}
                    onChange={(next) => limit(next ?? "")}
                    data={[
                      { value: "version", label: "仅所选版本" },
                      { value: "episode", label: "本集所有版本" },
                      { value: "work", label: "整部作品" },
                    ]}
                  />
                  {stream !== undefined && (
                    <p>
                      从 {selection[0].path} 提取第 {stream + 1} 条音频或字幕轨道，关联到{" "}
                      {selection[1].path}。请先确认两个版本的时间轴一致。
                    </p>
                  )}
                  {action !== "delete" && stream === undefined && (
                    <Select
                      disabled={busy}
                      label="目标目录"
                      value={root}
                      onChange={(next) => dest(next ?? "")}
                      data={lib.roots.map((label, i) => ({ label, value: String(i) }))}
                    />
                  )}
                  <Button
                    mt="md"
                    disabled={busy}
                    onClick={() =>
                      void run("", {
                        action,
                        track: stream,
                        scope,
                        root: Number(root),
                        items: selection.map((i) => ({ id: i.id, revision: Number(i.revision) })),
                      })
                    }
                  >
                    预览文件清单
                  </Button>
                </>
              ) : (
                <p>在库内勾选文件后可预览整理或删除清单。</p>
              )}
              <DeepChecks
                library={lib.id}
                item={selection.length === 1 ? selection[0] : undefined}
              />
              <Group justify="space-between">
                <h3>近期操作</h3>
                <Button variant="subtle" disabled={busy} onClick={() => void run("")}>
                  刷新记录
                </Button>
              </Group>
              {history.map((j) => (
                <details key={j.id}>
                  <summary>
                    {labels[j.action]} · {states[j.status]} · 已处理 {j.count} 个
                  </summary>
                  <small>
                    {new Date(j.updated).toLocaleString()} · 操作编号 {j.id}
                  </small>
                  <p>{j.message}</p>
                  {j.files.map((f) => (
                    <p key={f.path}>{paths(f)}</p>
                  ))}
                  {j.reversible && (
                    <Button
                      disabled={busy}
                      variant="light"
                      onClick={() => void run("/undo/" + j.id, {})}
                    >
                      预览撤销
                    </Button>
                  )}
                </details>
              ))}
            </>
          )}
        </div>
      </Drawer>
    </>
  );
}
