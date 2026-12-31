import { EmptyState } from "../ui/EmptyState";
import { Button, Group, Select } from "@mantine/core";
import { Activity, Clock3, Layers3, Pause, Play, SlidersHorizontal, Timer } from "lucide-react";
import { useEffect, useState } from "react";
import { Notice } from "../ui/Notice";
import type { Kind } from "./queue";
import { actions, names, bucket, pace } from "./queue";
import { FailureReasons } from "./failures/FailureReasons";
import { JobGroups } from "./JobGroups";
import { QueueSettings } from "./QueueSettings";
import { useJobQueue } from "./useJobQueue";
import "./queue.css";

function QueueWait({ seconds, sampled }: { seconds: number; sampled: number }) {
  const [now, setNow] = useState(Date.now);
  const left = Math.ceil(seconds - (Math.max(now, sampled) - sampled) / 1000);
  useEffect(() => {
    if (left <= 0) return;
    const id = setTimeout(() => setNow(Date.now()), 1000);
    return () => clearTimeout(id);
  }, [left, sampled, now]);
  return <span>{left > 0 ? "任务间隔中，" + left + " 秒后可领取新任务" : "等待调度"}</span>;
}

export function BackgroundJobs() {
  const [expanded, setExpanded] = useState(false);
  const {
    kind,
    setKind,
    selected,
    setSelected,
    pages,
    setPages,
    extra,
    query,
    mutation,
    limit,
    plan,
    rows,
    failures,
    filterFailures,
    selectable,
    busy,
    current,
    eligible,
  } = useJobQueue();
  const pending = query.data?.pending ?? 0;
  const speed = query.data?.speed ?? 0;
  const waiting = plan?.cron && !plan.open;
  const paused = limit?.slots === 0;
  const idle = !rows?.some((row) => row.status === "running") && pending > 0;
  const capped =
    selectable.length > 100 ||
    (!failures.matches &&
      rows?.some((r) => bucket(r.status) !== "done" && (r.available ?? 0) > 100));
  const reason = paused
    ? "已暂停接单"
    : waiting
      ? "等待接单时段"
      : limit?.idle && query.data?.playing
        ? "等待播放结束"
        : null;
  return (
    <section className="panel jobPanel">
      <div className="queueHeader">
        <Group gap="sm">
          <h2>后台任务</h2>
          {limit && (
            <span className="queueStatus" data-waiting={!!reason || idle}>
              {reason ?? (idle ? "等待调度" : pending ? "运行中" : "空闲")}
            </span>
          )}
        </Group>
        <Group gap="xs">
          <Button
            variant={expanded ? "light" : "default"}
            size="sm"
            leftSection={<SlidersHorizontal size={16} />}
            aria-expanded={expanded}
            aria-controls="queueSettings"
            onClick={() => setExpanded(!expanded)}
          >
            调度设置
          </Button>
          {limit && (
            <Button
              variant="light"
              size="sm"
              leftSection={limit.slots ? <Pause size={15} /> : <Play size={15} />}
              disabled={busy}
              onClick={() => {
                mutation.mutate({ ...limit, slots: limit.slots ? 0 : -1 });
              }}
            >
              {kind === "file"
                ? limit.slots
                  ? "暂停新操作"
                  : "允许新操作"
                : limit.slots
                  ? "暂停接单"
                  : "恢复接单"}
            </Button>
          )}
        </Group>
      </div>
      <div className="queueStrip">
        <div className="queueKind">
          <span>任务类型</span>
          <Select
            aria-label="后台类型"
            disabled={busy}
            allowDeselect={false}
            value={kind}
            data={Object.entries(names).map(([value, label]) => ({ value, label }))}
            onChange={(next) => {
              filterFailures("");
              mutation.reset();
              setPages([]);
              if (next) setKind(next as Kind);
            }}
          />
        </div>
        <div>
          <span>
            <Layers3 />
            待完成
          </span>
          <strong>{query.data ? pending.toLocaleString("zh-CN") : "—"}</strong>
        </div>
        <div>
          <span>
            <Activity />近 5 分钟
          </span>
          <strong>{query.data ? speed.toFixed(1) : "—"}</strong> 项/分钟
        </div>
        <div>
          <span>
            <Timer />
            预计剩余
          </span>
          <strong>{paused || waiting ? "—" : pace(speed, pending) || "—"}</strong>
        </div>
      </div>
      <QueueSettings
        expanded={expanded}
        kind={kind}
        limit={limit}
        plan={plan}
        busy={busy}
        save={mutation.mutate}
      />
      <FailureReasons
        key={kind}
        summary={failures}
        disabled={mutation.isPending}
        onChange={filterFailures}
      />
      <div className="queueTools">
        <small hidden={expanded && kind !== "file" && kind !== "deep"}>
          {kind === "file"
            ? "文件整理每次执行一项，暂停后当前操作会继续完成。"
            : kind === "deep"
              ? "全片解码，检查黑屏、冻结、静音、音画同步和解码异常。"
              : limit
                ? [
                    limit.cooldown ? "间隔 " + limit.cooldown + " 秒" : "无额外间隔",
                    limit.idle ? "仅空闲时执行" : "播放时降至一项",
                    limit.retries ? "失败重试 " + limit.retries + " 次" : "不自动重试",
                  ].join("　·　")
                : "正在读取队列…"}
        </small>
        {kind !== "file" && (selectable.length > 0 || selected.length > 0) && (
          <Group gap="xs">
            <Button
              size="xs"
              variant="subtle"
              disabled={mutation.isPending}
              onClick={() => setSelected(selected.length ? [] : selectable.slice(0, 100))}
            >
              {selected.length
                ? "清空选择 (" + selected.length + ")"
                : capped
                  ? "选择前 100 项"
                  : failures.matches
                    ? "选择可重试项 (" + selectable.length + ")"
                    : "全选未完成"}
            </Button>
            {!!selected.length && (
              <>
                {actions
                  .filter(([action]) => !failures.matches || action === "retry")
                  .map(([action, label, statuses]) => (
                    <Button
                      key={action}
                      size="xs"
                      variant="light"
                      disabled={!eligible(statuses)}
                      onClick={() => mutation.mutate({ kind, tokens: selected, action })}
                    >
                      {label}
                    </Button>
                  ))}
              </>
            )}
            {!!selected.length && !current && <Notice kind="warning">任务状态已变化。</Notice>}
          </Group>
        )}
      </div>
      {idle && !query.isError && (
        <div className="queueWait">
          <Clock3 size={16} />
          {reason ?? (
            <QueueWait seconds={query.data?.cooldownLeft ?? 0} sampled={query.dataUpdatedAt} />
          )}
        </div>
      )}
      {query.isError && <Notice kind="error">无法刷新后台任务</Notice>}
      {mutation.isError && <Notice kind="error">更改未完成。</Notice>}
      {rows?.length === 0 && !failures.matches && (
        <EmptyState icon={Layers3}>
          {kind === "file"
            ? "暂无文件整理记录。确认执行后才会显示，预览不计入记录。"
            : `暂无${names[kind]}记录`}
        </EmptyState>
      )}
      <JobGroups
        rows={rows}
        matches={failures.matches}
        pages={pages}
        setPages={setPages}
        extra={extra}
        kind={kind}
        busy={busy}
        selected={selected}
        setSelected={setSelected}
      />
    </section>
  );
}
