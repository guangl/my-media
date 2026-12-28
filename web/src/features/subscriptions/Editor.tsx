import { useState } from "react";
import { Button, Modal, Stack, Text } from "@mantine/core";
import { Pause, Play, Trash2 } from "lucide-react";
import { WorkDetails } from "./WorkDetails";
import { RowContent } from "./List";
import { Notice } from "../ui/Notice";
import type { Item } from "./model";

export function Editor({
  item,
  close,
  run,
}: {
  item: Item;
  close: () => void;
  run: (action: string, body: unknown) => Promise<void>;
}) {
  const [removing, setRemoving] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  async function act(remove: boolean) {
    setBusy(true);
    try {
      if (remove) await run("delete", { key: item.id });
      else await run("toggle", { keys: [item.id], enabled: !item.enabled });
      close();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }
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
      size={416}
      closeButtonProps={{ "aria-label": "关闭", size: 44, disabled: busy }}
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
          <RowContent item={item} selecting={false} />
        </div>
        {!removing && item.preparation?.details && (
          <WorkDetails details={item.preparation.details} />
        )}
        {removing ? (
          <Text size="sm">停止追踪这部作品，已入库的文件会保留。</Text>
        ) : (
          item.hint && (
            <Text size="sm" c="dimmed">
              {item.hint}
            </Text>
          )
        )}
        {error && <Notice kind="error">{error}</Notice>}
        <div className="subActions">
          {removing ? (
            <>
              <Button
                variant="default"
                disabled={busy}
                onClick={() => {
                  setRemoving(false);
                  setError("");
                }}
              >
                保留订阅
              </Button>
              <Button color="red" loading={busy} onClick={() => void act(true)}>
                确认取消
              </Button>
            </>
          ) : (
            <>
              <Button
                variant="light"
                color="red"
                disabled={busy}
                leftSection={<Trash2 size={16} aria-hidden />}
                onClick={() => {
                  setRemoving(true);
                  setError("");
                }}
              >
                取消订阅
              </Button>
              <Button
                leftSection={<Action size={16} aria-hidden />}
                loading={busy}
                onClick={() => void act(false)}
              >
                {item.enabled ? "暂停订阅" : "恢复订阅"}
              </Button>
            </>
          )}
        </div>
      </Stack>
    </Modal>
  );
}
