import { More } from "../common/More";
import { EmptyState } from "../ui/EmptyState";
import { Button, Checkbox, Progress, Text, Stack } from "@mantine/core";
import type { Row } from "./queue";
import { names, states, bucket, groups, remaining, jobDuration } from "./queue";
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
  "rows" | "pages" | "setPages" | "extra" | "kind" | "busy" | "selected" | "setSelected"
> & { matches?: Row[] };
export function JobGroups({
  rows,
  matches,
  pages,
  setPages,
  extra,
  kind,
  busy,
  selected,
  setSelected,
}: Props) {
  return (
    <>
      {groups.map(([key, title]) => {
        if (matches && key !== "attention") return null;
        const loaded = rows?.filter((row) => bucket(row.status) === key) ?? [];
        if (!matches && !loaded.length) return null;
        const items = matches ?? loaded;
        const total = loaded[0]?.available ?? loaded.length;
        const offset = 100 * (1 + pages.filter((p) => p.group === key).length);
        const next = extra[pages.findIndex((p) => p.group === key && p.offset === offset - 100)];
        function load() {
          if (next?.isError) void next.refetch();
          else
            setPages((old) =>
              old.some((p) => p.group === key && p.offset === offset)
                ? old
                : [...old, { group: key, offset }],
            );
        }
        return (
          <details
            key={kind + (matches ? "matches" : key)}
            className={"jobGroup " + key}
            open={
              key === "running" || key === "attention" || (key === "queued" && items.length <= 5)
            }
          >
            <summary>
              {matches ? "筛选结果" : title} <span>{matches ? matches.length : total}</span>
            </summary>
            {matches && !items.length && <EmptyState>已加载的任务中没有此类失败</EmptyState>}
            {items.map((row) => (
              <div
                className="jobEntry"
                key={row.control ?? row.updated + row.source}
                style={{ overflowWrap: "anywhere" }}
              >
                {row.control && key !== "done" && (
                  <Checkbox
                    aria-label={"选择 " + row.source}
                    disabled={busy || (selected.length >= 100 && !selected.includes(row.control))}
                    checked={selected.includes(row.control)}
                    onChange={() => {
                      const token = row.control;
                      if (token)
                        setSelected((prev) =>
                          prev.includes(token) ? prev.filter((v) => v !== token) : [...prev, token],
                        );
                    }}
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
                  <Button variant="subtle" loading={next?.isPending} disabled={busy} onClick={load}>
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
