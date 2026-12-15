import { Button, Card, Drawer, Group, NativeSelect, Stack, Text } from "@mantine/core";
import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import type { CatalogItem } from "../../gen/mymedia/v1/system_pb";

type Ref = Pick<CatalogItem, "id" | "revision" | "path">;
type Version = Ref & {
  bytes: number | null;
  mbps: number | null;
  eligible: boolean;
  playable: boolean;
  manual: boolean;
  technical: string;
  info: {
    width?: number;
    height?: number;
    resolution?: string;
    hdr?: string;
    video?: string;
    audio?: string[];
  } | null;
};
type Report = { versions: Version[]; preferred: string | null; recommended: string | null };

function describe(v: Version) {
  const i = v.info;
  const size = i?.height && i.width ? i.width + " × " + i.height : i?.resolution;
  return (
    [
      size,
      i?.video,
      i?.hdr === "yes" ? "HDR" : i?.hdr === "no" ? "SDR" : null,
      i?.audio?.join(" / "),
      v.mbps != null ? v.mbps.toFixed(2) + " Mbps" : null,
      v.bytes != null ? (v.bytes / 1048576).toFixed(1) + " MiB" : null,
    ]
      .filter(Boolean)
      .join(" · ") || v.technical
  );
}

export function Versions({
  library,
  selection,
  done,
}: {
  library: string;
  selection: CatalogItem[];
  done: () => void;
}) {
  const [opened, open] = useState(false);
  const [device, selectDevice] = useState("Mac");
  const [maxHeight, height] = useState("0");
  const [maxMbps, rate] = useState("0");
  const [codecs, codec] = useState("");
  const [busy, pending] = useState(false);
  const [error, notify] = useState("");
  const endpoint = "/manage/versions/" + library;
  const item = selection[0].id;
  const query = useQuery({
    queryKey: ["versions", library, item, device, maxHeight, maxMbps, codecs],
    enabled: opened && selection.length === 1,
    queryFn: async ({ signal }) => {
      const res = await fetch(
        endpoint + "?" + new URLSearchParams({ item, device, maxHeight, maxMbps, codecs }),
        { signal },
      );
      if (!res.ok) throw new Error();
      return (await res.json()) as Report;
    },
  });
  async function change(action: string, rows: Ref[]) {
    const membership = action === "merge" || action === "split";
    if (
      membership &&
      !window.confirm(
        action === "merge"
          ? "将所选文件合并为同一剪辑？将共享最近一次进度和书签。"
          : "将所选文件拆成独立剪辑？每份继承当前进度，之后分别记录。",
      )
    )
      return;
    pending(true);
    notify("");
    try {
      const res = await fetch(endpoint, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          action,
          device,
          items: rows.map(({ id, revision }) => ({ id, revision })),
        }),
      });
      if (!res.ok) throw new Error();
      if (membership) {
        open(false);
        done();
      } else await query.refetch();
    } catch {
      notify("未保存，请刷新后核对文件和季集编号。");
    } finally {
      pending(false);
    }
  }
  const report = query.data;
  return (
    <>
      <Button
        variant="light"
        type="button"
        onClick={() => {
          open(true);
          notify("");
        }}
      >
        管理版本
      </Button>
      <Drawer
        opened={opened}
        onClose={() => open(false)}
        title="管理版本"
        position="right"
        size="lg"
      >
        <Stack>
          {error && (
            <Text role="alert" c="red">
              {error}
            </Text>
          )}
          {selection.length > 1 ? (
            <>
              <Text>
                选中 {selection.length} 个文件。仅合并同一剪辑的不同画质，剧集的季集编号必须一致。
              </Text>
              {selection.map((v) => (
                <Text size="sm" key={v.id}>
                  {v.path}
                </Text>
              ))}
              <Group>
                <Button loading={busy} onClick={() => change("merge", selection)}>
                  合并为同一剪辑
                </Button>
                <Button
                  disabled={busy}
                  variant="default"
                  onClick={() => change("split", selection)}
                >
                  分别拆出
                </Button>
              </Group>
            </>
          ) : (
            <>
              <Text size="sm">
                勾选多个文件可手动归组。设备首选只在符合下方条件时生效。码率为全片平均值。
              </Text>
              <Group>
                <NativeSelect
                  label="播放设备"
                  value={device}
                  onChange={(e) => selectDevice(e.currentTarget.value)}
                  data={["Mac", "iPhone"]}
                />
                <NativeSelect
                  label="最高分辨率"
                  value={maxHeight}
                  onChange={(e) => height(e.currentTarget.value)}
                  data={[
                    { value: "0", label: "不限" },
                    ...["720", "1080", "2160"].map((v) => ({ value: v, label: v + "p" })),
                  ]}
                />
                <NativeSelect
                  label="可用带宽"
                  value={maxMbps}
                  onChange={(e) => rate(e.currentTarget.value)}
                  data={[
                    { value: "0", label: "不限" },
                    ...["5", "10", "25", "50", "100"].map((v) => ({
                      value: v,
                      label: v + " Mbps",
                    })),
                  ]}
                />
                <NativeSelect
                  label="支持编码"
                  value={codecs}
                  onChange={(e) => codec(e.currentTarget.value)}
                  data={[
                    { value: "", label: "不限" },
                    { value: "h264,hevc", label: "H.264 / HEVC" },
                    { value: "h264", label: "H.264" },
                  ]}
                />
              </Group>
              {query.isLoading && <Text>正在读取版本…</Text>}
              {query.isError && <Text role="alert">无法读取版本</Text>}
              {report && !report.recommended && (
                <Text>没有符合条件的版本。旧文件缺少参数时可在编辑页重新检测。</Text>
              )}
              {report?.versions.map((v) => (
                <Card key={v.id} withBorder>
                  <Text fw={600}>{v.path.split("/").at(-1)}</Text>
                  <Text size="sm" c="dimmed">
                    {v.path}
                  </Text>
                  <Text size="sm">{describe(v)}</Text>
                  <Group my="xs">
                    {v.id === report.recommended && <Text c="teal">推荐</Text>}
                    {v.id === report.preferred && <Text>设备首选</Text>}
                    {!v.eligible && <Text>{v.playable ? "超出条件或参数不足" : "暂不可播放"}</Text>}
                    <Text size="sm" c="dimmed">
                      {v.manual ? "手动归组" : "按文件名识别"}
                    </Text>
                  </Group>
                  <Group>
                    {report.preferred === v.id ? (
                      <Button
                        disabled={busy}
                        variant="default"
                        onClick={() => change("clear", [v])}
                      >
                        取消首选
                      </Button>
                    ) : (
                      <Button
                        disabled={busy || !v.playable}
                        variant="light"
                        onClick={() => change("prefer", [v])}
                      >
                        设为首选
                      </Button>
                    )}
                    {report.versions.length > 1 && (
                      <Button
                        disabled={busy}
                        variant="default"
                        onClick={() => change("split", [v])}
                      >
                        拆出此版本
                      </Button>
                    )}
                  </Group>
                </Card>
              ))}
            </>
          )}
        </Stack>
      </Drawer>
    </>
  );
}
