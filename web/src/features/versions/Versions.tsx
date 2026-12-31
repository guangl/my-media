import { Button, Card, Drawer, Group, Stack, Text } from "@mantine/core";
import { useState } from "react";
import { postJson } from "../../api/management";
import type { CatalogItem } from "../../gen/mymedia/v1/system_pb";
import { technicalSummary } from "../common/mediaFormat";
import { Notice } from "../ui/Notice";
import { VersionConditions, useVersions } from "./VersionConditions";
import { technicalValues } from "./comparison";
import type { Ref, Version } from "./comparison";

function describe(v: Version) {
  return (
    Object.values(technicalValues(v)).filter(Boolean).join(" · ") ||
    technicalSummary(v.technical, v.path)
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
  const [busy, pending] = useState(false);
  const [error, notify] = useState("");
  const endpoint = "/manage/versions/" + library;
  const { query, conditions, setConditions } = useVersions(
    library,
    selection[0],
    opened && selection.length === 1,
  );
  const { device } = conditions;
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
      const res = await postJson(endpoint, {
        action,
        device,
        items: rows.map(({ id, revision }) => ({ id, revision })),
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
          {error && <Notice kind="error">{error}</Notice>}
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
              <VersionConditions conditions={conditions} onChange={setConditions} />
              {query.isLoading && <Notice>正在读取版本…</Notice>}
              {query.isError && (
                <Notice
                  kind="error"
                  action={{ label: "重试", onClick: () => void query.refetch() }}
                >
                  无法读取版本
                </Notice>
              )}
              {report && !report.recommended && (
                <Notice>没有符合条件的版本。旧文件缺少参数时可在编辑页重新检测。</Notice>
              )}
              {report?.versions.map((v) => (
                <Card key={v.id} withBorder>
                  <Text fw={600}>{v.path.split("/").at(-1)}</Text>
                  <Text size="sm" c="dimmed">
                    {v.path}
                  </Text>
                  <Text size="sm">{describe(v)}</Text>
                  <Group my="xs">
                    {v.id === report.recommended && <Text c="var(--accent)">推荐</Text>}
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
