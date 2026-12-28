import { useState } from "react";
import { Button, Group, Modal, Stack, Text } from "@mantine/core";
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
  return (
    <Modal opened onClose={close} title={item.title} centered>
      <Stack>
        <Text>
          {item.status} · {item.progress}
        </Text>
        {item.hint && (
          <Text size="sm" c="dimmed">
            {item.hint}
          </Text>
        )}
        {error && <Notice kind="error">{error}</Notice>}
        <Group justify="space-between">
          <Button variant="light" disabled={busy} onClick={() => void act(false)}>
            {item.enabled ? "暂停订阅" : "恢复订阅"}
          </Button>
          <Button variant="subtle" color="red" disabled={busy} onClick={() => void act(true)}>
            取消订阅
          </Button>
        </Group>
      </Stack>
    </Modal>
  );
}
