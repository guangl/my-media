import { Button, Group, Input, Select, Stack, TextInput } from "@mantine/core";
import { useState } from "react";
import { api } from "../../api/client";
import type { GetStatusResponse } from "../../gen/mymedia/v1/system_pb";
import { useAction } from "../common/useAction";
import { ActionNotice } from "../ui/Notice";
import { NumberStepper } from "../ui/NumberStepper";
import { RadioGroup } from "../ui/OptionGroup";
import { Panel, SettingRow } from "../ui/Panel";
import { Services } from "./Services";

export function Settings({ data, refresh }: { data: GetStatusResponse; refresh: () => void }) {
  const [name, setName] = useState(data.serverName);
  const [capacity, setCapacity] = useState(String(data.cacheGib));

  const [mode, setMode] = useState(data.playbackCacheMode || "memory");
  const [budget, setBudget] = useState(String(data.playbackCacheMib || 1024));
  const [completionMode, setCompletionMode] = useState(data.completionMode || "next");
  const [subtitleMode, setSubtitleMode] = useState(data.subtitleMode || "zh");
  const validCapacity =
    Number.isInteger(Number(capacity)) && Number(capacity) >= 1 && Number(capacity) <= 65536;
  const validBudget =
    Number.isInteger(Number(budget)) && Number(budget) >= 16 && Number(budget) <= 2048;
  const { run, busy, feedback } = useAction();
  return (
    <>
      <Panel id="runtime" title="运行设置">
        <Stack>
          <div className="pair">
            <TextInput
              label="服务器名称"
              autoComplete="off"
              value={name}
              onChange={(e) => setName(e.target.value)}
            />
            <NumberStepper
              min={1}
              max={65536}
              label="缓存上限（GiB）"
              value={capacity}
              onChange={setCapacity}
              error={!validCapacity && "请输入 1 到 65536 之间的整数"}
            />
          </div>
          <SettingRow
            title={`可重新生成的缓存 · ${data.cacheMib.toFixed(1)} MiB`}
            description={`清空缓存不会删除原视频。缓存目录为 ${data.cacheDir}`}
          >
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
          </SettingRow>
          {data.completionMode && (
            <div className="pair">
              <div>
                <Input.Label labelElement="div">播放字幕</Input.Label>
                <RadioGroup
                  label="播放字幕"
                  value={subtitleMode}
                  onChange={setSubtitleMode}
                  options={[
                    { value: "zh", label: "自动选择中文（简体优先）" },
                    { value: "off", label: "关闭" },
                  ]}
                />
              </div>
              <Select
                label="片尾操作"
                value={completionMode}
                allowDeselect={false}
                onChange={(value) => value && setCompletionMode(value)}
                data={[
                  { value: "next", label: "连续播放" },
                  { value: "stop", label: "播完暂停" },
                  { value: "exit", label: "本集播完退出" },
                  { value: "one", label: "单集循环" },
                  { value: "loop", label: "列表循环" },
                  { value: "shuffle", label: "随机播放" },
                ]}
              />
            </div>
          )}
          {data.playbackCacheMode && (
            <>
              <div className="pair">
                <Select
                  label="播放缓存模式"
                  value={mode}
                  allowDeselect={false}
                  onChange={(value) => value && setMode(value)}
                  data={[
                    { value: "memory", label: "内存" },
                    { value: "hybrid", label: "混合（保留回退缓存）" },
                    { value: "disk", label: "磁盘优先" },
                  ]}
                />
                <NumberStepper
                  min={16}
                  max={2048}
                  label="每路播放缓存预算（MiB）"
                  value={budget}
                  onChange={setBudget}
                  error={!validBudget && "请输入 16 到 2048 之间的整数"}
                />
              </div>
              <p>
                新播放会话生效。播放器在设备上缓冲，系统播放器只按预算调整预缓冲时长，存储方式由系统管理。
              </p>
            </>
          )}
          <Group>
            <Button
              disabled={busy || !validCapacity || !validBudget}
              onClick={() =>
                run(async () => {
                  await api.updateSettings({
                    serverName: name,
                    cacheGib: Number(capacity),
                    scanLimit: data.scanLimit,
                    ...(data.completionMode && { completionMode, subtitleMode }),
                    ...(data.playbackCacheMode && {
                      playbackCacheMode: mode,
                      playbackCacheMib: Number(budget),
                    }),
                  });
                  refresh();
                  return "设置已保存";
                })
              }
            >
              保存系统设置
            </Button>
          </Group>
          <ActionNotice result={feedback} />
        </Stack>
      </Panel>
      <Services />
    </>
  );
}
