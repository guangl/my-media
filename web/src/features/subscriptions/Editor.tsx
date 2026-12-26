import { useState } from "react";
import { Alert, Button, Group, Modal, Stack, Text } from "@mantine/core";
import type { Show, Snapshot } from "./model";

export function Editor({
  id,
  initial,
  close,
  run,
  data,
}: {
  id: string;
  initial: Show;
  close: () => void;
  run: (action: string, body: unknown) => Promise<void>;
  data: Snapshot;
}) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const item = data.items.find((x) => x.id === id);
  async function act(remove: boolean) {
    setBusy(true);
    try {
      if (remove) await run("delete", { key: id });
      else await run("toggle", { keys: [id], enabled: !initial.enabled });
      close();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }
  return (
    <Modal opened onClose={close} title={item?.title} centered>
      <Stack>
        <Text>
          {item?.status} · {item?.progress}
        </Text>
        {error && <Alert>{error}</Alert>}
        <Group justify="space-between">
          <Button variant="light" disabled={busy} onClick={() => void act(false)}>
            {initial.enabled ? "暂停订阅" : "恢复订阅"}
          </Button>
          <Button variant="subtle" color="red" disabled={busy} onClick={() => void act(true)}>
            取消订阅
          </Button>
        </Group>
      </Stack>
    </Modal>
  );
}
