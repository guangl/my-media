import { useState } from "react";
import { Button, Group, Modal, Paper, Stack, Text } from "@mantine/core";
import { labels } from "../model";
import { roleLabels } from "./model";
import type { PersonRule } from "../model";
import "./people.css";

const dateFormat = new Intl.DateTimeFormat("zh-CN", {
  month: "numeric",
  day: "numeric",
  hour: "2-digit",
  minute: "2-digit",
});

export function People({
  rules,
  busy,
  send,
}: {
  rules: PersonRule[];
  busy: boolean;
  send: (action: string, body: unknown) => Promise<void>;
}) {
  const [removing, setRemoving] = useState<string>();
  const [expanded, setExpanded] = useState(false);
  const [checking, setChecking] = useState<string>();
  const shown = expanded ? rules : rules.slice(0, 4);
  const chosen = rules.find((r) => r.key === removing);
  if (!rules.length) return null;

  return (
    <Paper component="section" withBorder py="md">
      <Group justify="space-between">
        <h2>人物订阅</h2>
        {rules.length > 4 && (
          <Button variant="subtle" aria-expanded={expanded} onClick={() => setExpanded(!expanded)}>
            {expanded ? "收起" : "显示全部 " + rules.length + " 项"}
          </Button>
        )}
      </Group>
      <div className="personRules">
        {shown.map(({ key, name, kind, role, ref, enabled, at, added, error }) => {
          const status = !enabled ? "已暂停" : error ? "异常" : "订阅中";
          return (
            <div className="personRow" key={key}>
              <div>
                <Group gap="sm">
                  <h3>{name}</h3>
                  <span className="subState" data-state={status}>
                    {status}
                  </span>
                </Group>
                <p>
                  {labels[kind]} · {roleLabels[role]} · {ref}
                </p>
              </div>
              <div>
                <p>
                  自动添加 {added} 项{at > 0 && " · 上次检查 " + dateFormat.format(at * 1000)}
                </p>
                {error && (
                  <Text size="sm" c="red">
                    {error}
                  </Text>
                )}
              </div>
              <Group gap={4}>
                <Button
                  variant="light"
                  px="xs"
                  disabled={busy}
                  onClick={() => send("people", { op: "toggle", key, enabled: !enabled })}
                >
                  {enabled ? "暂停" : "恢复"}
                </Button>
                <Button
                  variant="subtle"
                  px="xs"
                  disabled={busy || !enabled}
                  loading={checking === key}
                  onClick={() => {
                    setChecking(key);
                    void send("people", { op: "refresh", key }).finally(() =>
                      setChecking(undefined),
                    );
                  }}
                >
                  检查更新
                </Button>
                <Button
                  variant="subtle"
                  px="xs"
                  color="red"
                  disabled={busy}
                  onClick={() => setRemoving(key)}
                >
                  取消人物订阅
                </Button>
              </Group>
            </div>
          );
        })}
      </div>
      {chosen && (
        <Modal opened centered title="取消人物订阅" onClose={() => setRemoving(undefined)}>
          <Stack>
            <Text>
              停止追踪{chosen.name}的{labels[chosen.kind]}新作（{roleLabels[chosen.role]}
              ）？已添加的作品订阅和文件会保留。
            </Text>
            <Group justify="flex-end">
              <Button variant="default" onClick={() => setRemoving(undefined)}>
                保留订阅
              </Button>
              <Button
                color="red"
                disabled={busy}
                onClick={() => {
                  setRemoving(undefined);
                  send("people", { op: "unfollow", key: chosen.key });
                }}
              >
                确认取消
              </Button>
            </Group>
          </Stack>
        </Modal>
      )}
    </Paper>
  );
}
