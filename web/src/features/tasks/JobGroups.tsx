import { More } from "../common/More";
import { EmptyState } from "../ui/EmptyState";
import { Button, Checkbox, Progress, Text, Stack } from "@mantine/core";
import { useState } from "react";
import { batchLimit, canSelect, pageSize } from "./focus/model";
import type { Row } from "./queue";
import { names, states, bucket, remaining, jobDuration } from "./queue";
import type { useJobQueue } from "./useJobQueue";

function WorkProgress({ row }: { row: Row }) {
  const frames = row.phase === "frame_review";
  const done = row.progress ?? 0;
  const total = row.total ?? 0;
  const eta =
    row.kind === "subtitle" && row.detail?.startsWith("本地音轨转写")
      ? null
      : remaining(row.elapsed ?? 0, done, total, row.typical);
  const percent = total > 0 ? Math.min(100, Math.floor((100 * done) / total)) : null;
  return (
    <span className="jobMetrics">
      <span className="jobPhase">{frames ? "画面核查" : row.detail || "处理中"}</span>
      {percent !== null && (
        <>
          <Progress value={percent} aria-label="处理进度" />
          <b>{frames ? done + " / " + total : percent + "%"}</b>
        </>
      )}
      <span className="jobClock">
        {eta !== null
          ? (done && total ? "预计剩余 " : "按历史估算剩余 ") + jobDuration(eta)
          : row.elapsed != null
            ? "已用 " + jobDuration(row.elapsed)
            : "刚开始"}
      </span>
    </span>
  );
}
type Props = Pick<
  ReturnType<typeof useJobQueue>,
  | "sections"
  | "focus"
  | "failures"
  | "pages"
  | "setPages"
  | "extra"
  | "kind"
  | "controlBusy"
  | "selected"
  | "setSelected"
>;
export function JobGroups({
  sections,
  focus,
  failures: { matches },
  pages,
  setPages,
  extra,
  kind,
  controlBusy,
  selected,
  setSelected,
}: Props) {
  const [expanded, setExpanded] = useState<Record<string, boolean>>({});
  const tokens = new Set(selected.map((row) => row.control));
  return (
    <>
      {sections.map(({ key, title, items, total }) => {
        const offset = pageSize * (1 + pages.filter((p) => p.group === key).length);
        const next = extra.find((q, i) => pages[i].group === key && (q.isError || q.isPending));
        const chosen = selected.some((row) => bucket(row.status) === key);
        function load() {
          if (next?.isError) void next.refetch();
          else
            setPages((old) =>
              old.some((p) => p.group === key && p.offset === offset)
                ? old
                : [...old, { group: key, offset }],
            );
        }
        const open =
          chosen ||
          (expanded[key] ??
            (focus !== "all" ||
              key === "running" ||
              key === "attention" ||
              (key === "queued" && items.length <= 5)));
        return (
          <details key={kind + key} className={"jobGroup " + key} open={open}>
            <summary
              onClick={(event) => {
                event.preventDefault();
                // A partial batch must never survive hiding a selected group.
                if (chosen) setSelected([]);
                setExpanded((old) => ({ ...old, [key]: !open }));
              }}
            >
              {title} <span>{matches ? items.length : total}</span>
              {!matches && total > pageSize && (
                <small>
                  已加载 {items.length} 项，共 {Math.ceil(total / pageSize)} 页
                </small>
              )}
            </summary>
            {matches && !items.length && <EmptyState>已加载的任务中没有此类失败</EmptyState>}
            {items.map((row) => (
              <div
                className="jobEntry"
                key={row.control ?? row.updated + row.source}
                style={{ overflowWrap: "anywhere" }}
              >
                {canSelect(row) && (
                  <Checkbox
                    aria-label={"选择 " + row.source}
                    disabled={
                      controlBusy || (selected.length >= batchLimit && !tokens.has(row.control))
                    }
                    checked={tokens.has(row.control)}
                    onChange={() =>
                      setSelected((prev) =>
                        tokens.has(row.control)
                          ? prev.filter((v) => v.control !== row.control)
                          : [...prev, row],
                      )
                    }
                  />
                )}
                <div style={{ flex: 1, minWidth: 0 }}>
                  <details className="jobDetail">
                    <summary>
                      <strong>{row.source?.split("/").pop() || names[kind]}</strong>
                      {key === "running" ? (
                        <WorkProgress row={row} />
                      ) : (
                        <time dateTime={row.updated}>
                          {new Date(row.updated).toLocaleString("zh-CN", {
                            month: "2-digit",
                            day: "2-digit",
                            hour: "2-digit",
                            minute: "2-digit",
                          })}
                        </time>
                      )}
                    </summary>
                    <div className="jobPath">
                      <span>文件路径</span>
                      <code>{row.source}</code>
                    </div>
                    {key !== "attention" &&
                      key !== "running" &&
                      !(kind === "metadata" && row.retry_at && row.status === "queued") && (
                        <p>{row.detail}</p>
                      )}
                  </details>
                  {key === "attention" && (
                    <span className="warn">
                      {states[row.status] ?? row.status} · {row.detail}
                    </span>
                  )}
                  {row.blocked && <small>等待前置任务完成</small>}
                  {row.scanning && <small>扫描结束后核查画面</small>}

                  {row.retry_at && row.status === "queued" && (
                    <Stack gap={3}>
                      {kind === "metadata" && row.detail && (
                        <Text size="sm" className="warn">
                          {row.detail}
                        </Text>
                      )}
                      <Text size="sm" c="dimmed">
                        {new Date(row.retry_at).toLocaleString("zh-CN")} 自动重试
                      </Text>
                    </Stack>
                  )}
                </div>
              </div>
            ))}
            {(offset < total || next?.isError || next?.isPending) &&
              (matches ? (
                <div className="loadMore">
                  <Button
                    variant="subtle"
                    loading={next?.isPending}
                    disabled={controlBusy && !next?.isError}
                    onClick={load}
                  >
                    {next?.isError ? "加载失败，点击重试" : "加载更多需要处理的任务"}
                  </Button>
                </div>
              ) : (
                <More busy={!!next?.isPending} failed={!!next?.isError} load={load} />
              ))}
          </details>
        );
      })}
    </>
  );
}
