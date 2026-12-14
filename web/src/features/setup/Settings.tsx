import { Button, TextInput, NativeSelect, Group, Stack } from "@mantine/core";
import { useState } from "react";
import { api } from "../../api/client";
import type { GetStatusResponse } from "../../gen/mymedia/v1/system_pb";
import { useAction } from "./useAction";
import { Services } from "./Services";

export function Settings({ data, refresh }: { data: GetStatusResponse; refresh: () => void }) {
  const [name, setName] = useState(data.serverName);
  const [capacity, setCapacity] = useState(String(data.cacheGib));
  const [limit, setLimit] = useState(String(data.scanLimit));
  const { run, busy, feedback } = useAction();
  return (
    <section className="panel">
      <details>
        <summary>系统设置与服务连接</summary>
        <Stack mt="lg">
          <div className="pair">
            <TextInput label="服务器名称" value={name} onChange={(e) => setName(e.target.value)} />
            <NativeSelect
              label="同时扫描的媒体库上限"
              data={["1", "2", "3", "4"]}
              value={limit}
              onChange={(e) => setLimit(e.target.value)}
            />
          </div>
          <TextInput
            type="number"
            min={1}
            max={65536}
            label="缓存上限（GiB）"
            value={capacity}
            onChange={(e) => setCapacity(e.target.value)}
          />
          <div>
            派生缓存 · {data.cacheMib.toFixed(1)} MiB<p>{data.cacheDir}</p>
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
                    scanLimit: Number(limit),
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
            <Button
              variant="light"
              disabled={busy}
              onClick={() => run(async () => (await api.services({ action: "redis" })).result)}
            >
              检查 Redis
            </Button>
          </Group>
          {feedback}
          <Services />
        </Stack>
      </details>
    </section>
  );
}
