import { EmptyState } from "../ui/EmptyState";
import { useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { Badge, Button, Checkbox, Group, Select, TextInput } from "@mantine/core";
import { Notice } from "../ui/Notice";
import { Pager } from "../ui/Pager";
import { SearchField } from "../ui/SearchField";
import { call, kinds, states } from "./model";
import type { Job } from "./model";
import type { HistoryActions } from "./actions";

const actions: Record<string, string> = {
  pause: "暂停",
  resume: "继续",
  retry: "重试",
  cancel: "取消",
};
const controls: Record<string, string[]> = {
  queued: ["pause", "cancel"],
  running: ["pause", "cancel"],
  failed: ["retry", "cancel"],
  paused: ["resume", "cancel"],
  review: ["cancel"],
};
export function useHarvestHistory(libraryId: string, active: boolean) {
  const [batch, setBatch] = useState("");
  const [q, setQ] = useState("");
  const [status, setStatus] = useState("");
  const [type, setType] = useState("");
  const [language, setLanguage] = useState("");
  const [offset, setOffset] = useState(0);
  const [checked, setChecked] = useState<Job[]>([]);
  const filters = { batch, q, status, kind: type, language, offset };
  const jobs = useQuery({
    queryKey: ["harvest", libraryId, filters],
    queryFn: () => call<Job[]>(libraryId, "list", filters),
    enabled: active,
    refetchInterval: 3000,
  });
  const rows = jobs.data ?? [];
  const total = rows[0]?.total ?? 0;
  function reset(id: string) {
    setOffset(0);
    setBatch(id);
    setChecked([]);
    setStatus("");
    setType("");
    setQ("");
    setLanguage("");
  }
  return {
    batch,
    q,
    setQ,
    status,
    setStatus,
    type,
    setType,
    language,
    setLanguage,
    offset,
    setOffset,
    checked,
    setChecked,
    jobs,
    rows,
    total,
    reset,
  };
}

export function HarvestHistory({
  list,
  history,
  open,
  busy,
  run,
  change,
  exportIds,
  corrections,
  exports,
}: HistoryActions & {
  list: ReturnType<typeof useHarvestHistory>;
  history: (id?: string) => void;
  open: (job: Job) => Promise<void>;
}) {
  const {
    batch,
    q,
    setQ,
    status,
    setStatus,
    type,
    setType,
    language,
    setLanguage,
    offset,
    setOffset,
    checked,
    setChecked,
    jobs,
    rows,
    total,
  } = list;
  return (
    <>
      <div className="harvestFields">
        <SearchField
          aria-label="搜索历史"
          placeholder="搜索历史"
          value={q}
          onChange={(term) => {
            setQ(term);
            setOffset(0);
          }}
        />
        <Select
          aria-label="任务状态"
          value={status}
          data={[
            { label: "全部状态", value: "" },
            ...Object.entries(states).map(([value, label]) => ({ value, label })),
          ]}
          onChange={(next) => {
            setStatus(next ?? "");
            setOffset(0);
          }}
        />
        <Select
          aria-label="作品类型"
          value={type}
          data={[
            { label: "全部类型", value: "" },
            ...Object.entries(kinds).map(([value, label]) => ({ value, label })),
          ]}
          onChange={(next) => {
            setType(next ?? "");
            setOffset(0);
          }}
        />
        <TextInput
          aria-label="原始语言"
          placeholder="原始语言，如 ja"
          value={language}
          onChange={(e) => {
            setLanguage(e.target.value);
            setOffset(0);
          }}
        />
      </div>
      {batch && (
        <Group gap={4}>
          <Button size="xs" variant="subtle" onClick={() => history()}>
            全部批次
          </Button>
          <b>批次 {batch.slice(0, 8)}</b>
          {Object.entries(actions).map(([a, title]) => (
            <Button
              key={a}
              variant="light"
              size="xs"
              disabled={busy}
              onClick={() => run(() => change(a, { batch }))}
            >
              {title}整批
            </Button>
          ))}
        </Group>
      )}
      {jobs.isError && (
        <Notice kind="error" action={{ label: "重新读取", onClick: () => void jobs.refetch() }}>
          读取任务失败
        </Notice>
      )}
      {!jobs.isError && jobs.data && !rows.length && <EmptyState>暂无匹配记录</EmptyState>}
      {rows.length > 0 && (
        <Group>
          <Button
            variant="subtle"
            size="xs"
            onClick={() =>
              setChecked(rows.filter((j) => ["review", "failed", "done"].includes(j.status)))
            }
          >
            选择本页
          </Button>
          <Button size="xs" variant="subtle" onClick={() => setChecked([])}>
            清空 ({checked.length})
          </Button>
        </Group>
      )}
      {!!checked.length && (
        <>
          <details>
            <summary>统一纠正所选作品</summary>
            {corrections}
          </details>
          {exports}
          {checked.every((j) => j.status === "done" && j.request.targets?.length) && (
            <Button
              variant="light"
              disabled={busy}
              onClick={() => run(() => change("apply", { ids: checked.map((j) => j.id) }))}
            >
              批量补齐原选条目
            </Button>
          )}
          <Button
            disabled={busy || checked.some((j) => j.status !== "done")}
            onClick={() => run(() => exportIds(checked.map((j) => j.id)))}
          >
            导出所选作品
          </Button>
        </>
      )}
      {rows.map((job) => (
        <article key={job.id}>
          <Checkbox
            aria-label={"选择 " + job.request.query}
            disabled={!["review", "failed", "done"].includes(job.status)}
            checked={checked.some((j) => j.id === job.id)}
            onChange={(e) =>
              setChecked(
                e.target.checked ? [...checked, job] : checked.filter((j) => j.id !== job.id),
              )
            }
          />
          <div className="job">
            <b>{job.title || job.request.query}</b>
            <small>
              {kinds[job.request.kind]} · {new Date(job.created).toLocaleString()}{" "}
              {job.applied ? " · 已写入" : ""}
            </small>
            {job.output && (
              <small>
                {job.output === "pending"
                  ? "正在导出"
                  : job.output === "failed"
                    ? "导出失败"
                    : "已导出"}
              </small>
            )}
            {job.note && <small>{job.note}</small>}
          </div>
          <Group gap={4}>
            <Badge variant="light">{states[job.status]}</Badge>
            {!batch && (
              <Button variant="subtle" size="xs" onClick={() => history(job.batch)}>
                查看批次
              </Button>
            )}
            {["done", "failed", "review"].includes(job.status) && (
              <Button
                size="xs"
                variant="light"
                disabled={busy}
                onClick={() => run(() => open(job))}
              >
                {job.status === "done" ? "查看结果" : "纠正匹配"}
              </Button>
            )}
            {controls[job.status]?.map((a) => (
              <Button
                key={a}
                variant="subtle"
                size="xs"
                disabled={busy}
                onClick={() => run(() => change(a, { id: job.id }))}
              >
                {actions[a]}
              </Button>
            ))}
          </Group>
        </article>
      ))}
      <Pager
        label="采集历史分页"
        offset={offset}
        pageSize={30}
        total={total}
        onChange={setOffset}
        disabled={jobs.isLoading}
      >
        共 {total} 条
      </Pager>
    </>
  );
}
