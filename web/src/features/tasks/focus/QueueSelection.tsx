import { Button, Group } from "@mantine/core";
import { Notice } from "../../ui/Notice";
import type { useJobQueue } from "../useJobQueue";
import { batchLimit, sharedActions } from "./model";

type Props = Pick<
  ReturnType<typeof useJobQueue>,
  | "kind"
  | "focus"
  | "selected"
  | "setSelected"
  | "selectable"
  | "failed"
  | "failures"
  | "controlBusy"
  | "current"
  | "mutation"
>;

export function QueueSelection({
  kind,
  focus,
  selected,
  setSelected,
  selectable,
  failed,
  failures,
  controlBusy,
  current,
  mutation,
}: Props) {
  if (kind === "file" || (!selectable.length && !selected.length)) return null;
  const available = sharedActions(selected);
  return (
    <Group className="queueSelection" gap="xs">
      <small>仅选已加载任务，最多 {batchLimit} 项</small>
      {!selected.length ? (
        <>
          {failed.length > 0 && (
            <Button
              size="xs"
              variant="light"
              disabled={controlBusy}
              onClick={() => setSelected(failed)}
            >
              {failures.reason
                ? "选择可重试项 (" + failed.length + ")"
                : "仅选失败项（" + failed.length + "）"}
            </Button>
          )}
          {selectable.some((row) => row.status !== "failed") && (
            <Button
              size="xs"
              variant="subtle"
              disabled={controlBusy}
              onClick={() => setSelected(selectable.slice(0, batchLimit))}
            >
              {selectable.length >= batchLimit
                ? "选择前 100 项"
                : focus === "all"
                  ? "全选未完成"
                  : "全选本组"}
            </Button>
          )}
        </>
      ) : (
        <>
          <Button size="xs" variant="subtle" onClick={() => setSelected([])}>
            清空选择 ({selected.length})
          </Button>
          {available.map(([action, label]) => (
            <Button
              key={action}
              size="xs"
              variant="light"
              disabled={controlBusy || !current}
              onClick={() =>
                mutation.mutate({ kind, tokens: selected.map((row) => row.control), action })
              }
            >
              {label}
            </Button>
          ))}
          {!current ? (
            <Notice kind="warning">任务状态已变化，请清空后重新选择。</Notice>
          ) : (
            !available.length && <small>所选任务没有共同操作，请按状态分批选择。</small>
          )}
        </>
      )}
    </Group>
  );
}
