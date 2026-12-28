import { api } from "../../api/client";
import { getResponse, postJson, readJson } from "../../api/management";
import type { Source } from "./fileOutcome";
import {
  deletionSources,
  fileOutcome,
  matchesDeletion,
  matchesRename,
  validSelection,
  verifiedDeletion,
} from "./fileOutcome";
import { localOnly } from "../libraries/options";
import { DeepChecks } from "./DeepChecks";
import { Notice } from "../ui/Notice";
import { useRef, useState } from "react";
import { Button, Checkbox, Drawer, Group, Select, TextInput } from "@mantine/core";
import type { Library } from "../../gen/mymedia/v1/system_pb";

const labels = {
  extract: "提取轨道",
  copy: "复制",
  link: "建立硬链接",
  move: "移动",
  delete: "永久删除",
};
const states = { running: "执行中", done: "已完成", stopped: "已停止", interrupted: "中断" };
type Entry = {
  item?: string | null;
  path: string;
  target?: string;
  track?: { convert_text?: boolean };
};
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
  subscriptions?: string[];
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
  selection: Source[];
  cleanup?: boolean;
  stream?: number;
  onOpenChange?: (opened: boolean) => void;
  done: () => void;
}) {
  const [opened, open] = useState(false);
  const inFlight = useRef(false);
  const [busy, lock] = useState(false);
  const renameOnly = localOnly(lib.kind);
  const [action, choose] = useState("copy");
  const rename = action === "rename";
  const [deleteSubscriptions, setDeleteSubscriptions] = useState(true);
  const [scope, limit] = useState("version");
  const [root, dest] = useState("0");
  const [history, list] = useState<Job[]>([]);
  const [historyFailed, setHistoryFailed] = useState(false);
  const [plan, show] = useState<Preview>();
  const selectionKey = JSON.stringify(
    selection.map(({ id, path, revision }) => [id, path, revision]),
  );
  const [previewKey, remember] = useState<string>();
  const stale = previewKey !== undefined && previewKey !== selectionKey;
  const ready = validSelection(selection);
  const [phrase, type] = useState("");
  const [error, warn] = useState("");
  const [unconfirmed, track] = useState<string>();
  const [notice, tell] = useState("");
  const submitted = history.find((job) => job.id === unconfirmed);
  const needsReview = !!unconfirmed && (!submitted || submitted.action === "delete");
  const running = history.some((job) => job.status === "running");
  const blocked = running || needsReview || historyFailed;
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
    const response = body ? await postJson(base + path, body) : await getResponse(base + path);
    if (!response.ok) throw new Error((await response.text()) || "操作失败");
    return response.json();
  }
  async function run(path: string, body?: object) {
    // A second activation can arrive before React disables the button.
    const executing = path === "/execute";
    if (inFlight.current) return;
    if (executing) {
      if (blocked || !plan || stale || phrase !== required) return;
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
        const deleting = path === "" && action === "delete";
        const renaming = path === "" && rename;
        const undo = path.startsWith("/undo/")
          ? history.find((job) => path === "/undo/" + job.id)
          : undefined;
        if ((deleting || renaming) && !ready) throw new Error("请重新选择 1 至 100 个有效文件。");
        const result = await request(path, body);
        if (executing && plan) {
          if (remove && !verifiedDeletion(plan, result)) {
            throw new Error(
              "未收到匹配的删除回执，请核对磁盘和操作记录，勿直接重试。操作编号 " + plan.token,
            );
          }
          try {
            forget(plan.token);
          } catch {
            warn("已执行，但未能清除本地操作编号。请刷新记录。");
          }
          track(undefined);
          done();
          tell("已处理 " + result.completed + " 个文件，媒体库将重新扫描。");
        } else {
          const expectedAction = undo
            ? undo.action === "move"
              ? "move"
              : "delete"
            : renaming
              ? "move"
              : action;
          if (result.action !== expectedAction)
            throw new Error("预览操作与请求不一致，请重新核对。");
          if (result.action === "delete") {
            const sources = deleting
              ? await deletionSources(
                  selection,
                  scope,
                  async (item) => {
                    const query = new URLSearchParams({ item, device: "Mac" });
                    const report = await readJson<{ versions: Source[] }>(
                      "/manage/versions/" + lib.id + "?" + query,
                      { cache: "no-store" },
                    );
                    return report.versions;
                  },
                  (series, after) =>
                    api.catalog({
                      libraryId: lib.id,
                      exactSeries: series,
                      sort: "last_watch_desc",
                      skipStats: true,
                      displayOnly: true,
                      episodeIndex: true,
                      after,
                    }),
                )
              : undefined;
            if (
              !matchesDeletion(
                result,
                sources,
                undo?.files.map((f) => f.target),
                deleting && deleteSubscriptions,
              )
            ) {
              throw new Error("删除清单与所选范围不一致，已停止。请刷新媒体库并核对完整路径。");
            }
          }
          if (renaming && !matchesRename(result, selection))
            throw new Error("改名清单与所选文件或原目录不一致，请重新预览。");
          remember(deleting || renaming ? selectionKey : undefined);
          show(result);
        }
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
        const job = jobs.find((row) => row.id === pending);
        // A history entry cannot replace the path-verification receipt.
        if (job && job.status !== "running" && job.action !== "delete") forget(pending);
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
          if (renameOnly) choose("rename");
          setDeleteSubscriptions(true);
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
        <div className="inventory catalogInventory">
          {error && <Notice kind="error">{error}</Notice>}
          {!busy && unconfirmed && (
            <Notice
              kind={needsReview ? "error" : submitted?.status === "done" ? "success" : "warning"}
            >
              {fileOutcome(unconfirmed, history)}
              {needsReview && !running && " 请核对磁盘和操作编号 " + unconfirmed}
            </Notice>
          )}
          {!busy && running && submitted?.status !== "running" && (
            <Notice kind="warning">另有文件操作正在执行，请稍后刷新记录。</Notice>
          )}
          {!busy && needsReview && !historyFailed && !running && !plan && (
            <Button variant="subtle" onClick={acknowledge}>
              已核对磁盘，解除本次操作的重试限制
            </Button>
          )}
          {notice && <Notice kind="success">{notice}</Notice>}
          {plan ? (
            <>
              <h3>
                {rename && previewKey !== undefined ? "按模板原地改名" : labels[plan.action]} ·{" "}
                {plan.files.length} 个文件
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
              {remove &&
                previewKey !== undefined &&
                deleteSubscriptions &&
                plan.subscriptions &&
                (plan.subscriptions.length ? (
                  <Notice kind="warning">
                    将同时删除 {plan.subscriptions.length} 个订阅
                    {plan.subscriptions.map((label, index) => (
                      <div key={index}>{label}</div>
                    ))}
                  </Notice>
                ) : (
                  <p>未匹配到关联订阅。</p>
                ))}
              {plan.files.map((f) => (
                <article key={f.path}>
                  <p style={{ overflowWrap: "anywhere" }}>
                    {remove && previewKey !== undefined && (f.item ? "源文件 · " : "附件 · ")}
                    {paths(f)}
                  </p>
                  {f.track?.convert_text && (
                    <p>文本字幕将转为 SRT，可能丢失样式和定位。原轨道保留。</p>
                  )}
                  <small>
                    {f.bytes.toLocaleString()} 字节 · {f.links} 个硬链接
                  </small>
                </article>
              ))}
              <Notice kind={remove ? "warning" : "info"}>
                {remove ? "永久删除无法恢复。" : "不会覆盖已有文件。"}请逐项核对路径，预览 10
                分钟内有效。
              </Notice>
              {stale && <Notice kind="error">所选文件已变化，请取消预览后重新核对。</Notice>}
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
                  disabled={busy || blocked || stale || phrase !== required}
                  onClick={() => void run("/execute", { token: plan.token, confirm: phrase })}
                >
                  {rename && previewKey !== undefined ? "执行改名" : "执行" + labels[plan.action]}
                </Button>
              </Group>
            </>
          ) : (
            <>
              {selection.length ? (
                <>
                  <h3>已选 {selection.length} 项</h3>
                  {action === "delete" && (
                    <>
                      {selection.map((row, index) => (
                        <p key={row.id + ":" + index} style={{ overflowWrap: "anywhere" }}>
                          {row.path}
                        </p>
                      ))}
                      {!ready && <Notice kind="error">请重新选择 1 至 100 个有效文件。</Notice>}
                    </>
                  )}
                  <Select
                    disabled={busy || cleanup || stream !== undefined}
                    label="操作方式"
                    value={action}
                    onChange={(next) => choose(next ?? "")}
                    data={Object.entries({ ...labels, rename: "按模板原地改名" })
                      .filter(([value]) =>
                        renameOnly
                          ? value === "rename"
                          : (value === "extract") === (stream !== undefined),
                      )
                      .map(([value, label]) => ({ value, label }))}
                  />
                  {rename ? (
                    <Notice kind="info">
                      使用「{lib.name}」的命名模板 <code>{lib.naming}</code>
                      。仅使用最后一段改名，保留目录和扩展名，同名字幕等附件一起改名。可在设置的“文件命名”中修改模板。
                    </Notice>
                  ) : (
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
                  )}
                  {action === "delete" && (
                    <Checkbox
                      label="同时删除关联订阅"
                      description={
                        lib.kind === "series"
                          ? "即使只删除一个版本，也会取消对应整季的订阅。"
                          : undefined
                      }
                      mt="sm"
                      checked={deleteSubscriptions}
                      disabled={busy}
                      onChange={(event) => setDeleteSubscriptions(event.currentTarget.checked)}
                    />
                  )}
                  {stream !== undefined && (
                    <p>
                      从 {selection[0].path} 提取第 {stream + 1} 条音频或字幕轨道，关联到{" "}
                      {selection[1].path}。请先确认两个版本的时间轴一致。
                    </p>
                  )}
                  {!rename && action !== "delete" && stream === undefined && (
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
                    disabled={busy || ((rename || action === "delete") && !ready)}
                    onClick={() =>
                      void run("", {
                        action: rename ? "move" : action,
                        deleteSubscriptions:
                          (action === "delete" && deleteSubscriptions) || undefined,
                        track: stream,
                        scope: rename ? "rename" : scope,
                        root: rename ? 0 : Number(root),
                        items: selection.map((i) => ({ id: i.id, revision: Number(i.revision) })),
                      })
                    }
                  >
                    {rename ? "预览实际改名" : "预览文件清单"}
                  </Button>
                </>
              ) : (
                <p>在库内勾选文件后可预览整理或删除清单。</p>
              )}
              {!renameOnly && (
                <DeepChecks
                  library={lib.id}
                  item={selection.length === 1 ? selection[0] : undefined}
                />
              )}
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
