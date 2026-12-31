import { useState } from "react";
import { Button, Modal, SimpleGrid, Stack, Text } from "@mantine/core";
import { Captions, CircleAlert, Pause, Play, Trash2 } from "lucide-react";
import { WorkDetails } from "./WorkDetails";
import { RowContent } from "./List";
import { Notice } from "../ui/Notice";
import { displaySummary } from "./model";
import type { Item, Snapshot } from "./model";
import { RecentEvents } from "./recent/RecentEvents";
import { workTitle } from "./watchlist/model";

export function Editor({
  item,
  events,
  live,
  close,
  run,
}: {
  item: Item;
  events: Snapshot["events"];
  live: boolean;
  close: () => void;
  run: (action: string, body: unknown) => Promise<void>;
}) {
  const [removing, setRemoving] = useState(false);
  const [busy, setBusy] = useState<"delete" | "toggle" | "backfill">();
  const [error, setError] = useState("");
  async function act(action: "delete" | "toggle" | "backfill") {
    setBusy(action);
    try {
      if (action !== "toggle") await run(action, { key: item.id });
      else await run("toggle", { keys: [item.id], enabled: !item.enabled });
      close();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(undefined);
    }
  }
  const preparation = item.preparation;
  const details = preparation?.details;
  const title = workTitle(item);
  const hasDetails =
    details &&
    (displaySummary(details.summary) ||
      details.date ||
      details.genres ||
      details.actors ||
      details.directors ||
      (details.title && details.title !== title));
  const backfill = item.enabled && item.status === "待补齐";
  const Action = item.enabled ? Pause : Play;
  return (
    <Modal
      opened
      onClose={() => {
        if (!busy) close();
      }}
      title={removing ? "确认取消订阅？" : "管理订阅"}
      centered
      radius="lg"
      padding="lg"
      size={448}
      closeButtonProps={{ "aria-label": "关闭", size: 44, disabled: !!busy }}
      classNames={{ content: "subEditor", header: "subEditorHeader" }}
    >
      <Stack gap="md">
        <div
          className="subRow subSummary"
          data-kind={item.kind}
          data-state={item.status}
          tabIndex={-1}
          data-autofocus
        >
          <RowContent item={item} selecting={false} summary />
        </div>
        {removing ? (
          <Text size="sm">停止追踪这部作品，已入库的文件会保留。</Text>
        ) : (
          <>
            <RecentEvents item={item} events={events} />
            {item.hint && item.status !== "异常" && (
              <div className="subHint">
                <CircleAlert size={17} aria-hidden /> <span>{item.hint}</span>
              </div>
            )}
            {preparation?.subtitles && (
              <div className="subPreparation">
                <Captions size={18} aria-hidden />
                <span>
                  {(item.kind === "anime" || item.kind === "series") && preparation.episode
                    ? "第 " + preparation.episode + " 集"
                    : ""}
                  字幕 · {preparation.subtitles}
                </span>
              </div>
            )}
            {preparation &&
              (hasDetails ? (
                <details className="subInfoDisclosure">
                  <summary>
                    作品资料 <span>{preparation.metadata}</span>
                  </summary>
                  <WorkDetails details={details} heading={title} />
                </details>
              ) : (
                <Text size="sm" c="var(--muted)">
                  作品资料 · {preparation.metadata}
                </Text>
              ))}
          </>
        )}
        {error && <Notice kind="error">{error}</Notice>}
        {!removing && backfill && (
          <Stack gap="xs">
            <Button
              disabled={!live || !!busy}
              loading={busy === "backfill"}
              onClick={() => void act("backfill")}
            >
              立即补齐
            </Button>
            <Text size="xs" c="var(--muted)">
              {live ? "每 15 分钟自动检查缺集，匹配后自动下载。" : "仅在自动调度开启后可补齐。"}
            </Text>
          </Stack>
        )}
        <SimpleGrid cols={2} spacing="xs">
          {removing ? (
            <>
              <Button
                variant="default"
                disabled={!!busy}
                onClick={() => {
                  setRemoving(false);
                  setError("");
                }}
              >
                保留订阅
              </Button>
              <Button color="red" loading={busy === "delete"} onClick={() => void act("delete")}>
                确认取消
              </Button>
            </>
          ) : (
            <>
              <Button
                variant="subtle"
                color="red"
                disabled={!!busy}
                leftSection={<Trash2 size={16} aria-hidden />}
                onClick={() => {
                  setRemoving(true);
                  setError("");
                }}
              >
                取消订阅
              </Button>
              <Button
                variant={backfill ? "default" : "light"}
                leftSection={<Action size={16} aria-hidden />}
                disabled={!!busy}
                loading={busy === "toggle"}
                onClick={() => void act("toggle")}
              >
                {item.enabled ? "暂停订阅" : "恢复订阅"}
              </Button>
            </>
          )}
        </SimpleGrid>
      </Stack>
    </Modal>
  );
}
