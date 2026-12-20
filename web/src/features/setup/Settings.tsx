import { Button, TextInput, Group, Stack } from "@mantine/core";
import { useState } from "react";
import { api } from "../../api/client";
import type { GetStatusResponse } from "../../gen/mymedia/v1/system_pb";
import { useAction } from "./useAction";
import { Services } from "./Services";

export function Settings({ data, refresh }: { data: GetStatusResponse; refresh: () => void }) {
  const [name, setName] = useState(data.serverName);
  const [capacity, setCapacity] = useState(String(data.cacheGib));

  const { run, busy, feedback } = useAction();
  return (
    <>
      <section id="runtime" className="panel">
        <Stack>
          <h2>运行设置</h2>
          <div className="pair">
            <TextInput
              label="服务器名称"
              autoComplete="off"
              value={name}
              onChange={(e) => setName(e.target.value)}
            />
            <TextInput
              type="number"
              min={1}
              max={65536}
              label="缓存上限（GiB）"
              value={capacity}
              onChange={(e) => setCapacity(e.target.value)}
            />
          </div>
          <div>
            可重新生成的缓存 · {data.cacheMib.toFixed(1)} MiB
            <p>清空缓存不会删除原视频。缓存目录为 {data.cacheDir}</p>
          </div>
          <Group>
            <Button
              disabled={busy}
              color="cyan"
              onClick={() =>
                run(async () => {
                  await api.updateSettings({
                    serverName: name,
                    cacheGib: Number(capacity),
                    scanLimit: data.scanLimit,
                  });
                  refresh();
                  return "设置已保存";
                })
              }
            >
              保存系统设置
            </Button>
            <Button
              variant="light"
              disabled={busy}
              onClick={() => {
                if (confirm("清空可重新生成的派生缓存？"))
                  void run(async () => {
                    await api.updateSettings({ clearCache: true });
                    refresh();
                    return "缓存已清空";
                  });
              }}
            >
              清空缓存
            </Button>
          </Group>
          {feedback}
        </Stack>
      </section>
      <Services />
    </>
  );
}
