import { Button, Group, Select } from "@mantine/core";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";

const modes = [
  { value: "first", label: "首集保留" },
  { value: "off", label: "关闭" },
  { value: "manual", label: "手动跳过" },
  { value: "auto", label: "自动跳过" },
];
type Policy = { opening: string; ending: string };
const queryKey = ["skipDefaults"];
async function defaults(update?: Policy, signal?: AbortSignal): Promise<Policy> {
  const response = await fetch(
    "/manage/skip-defaults",
    update
      ? {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify(update),
        }
      : { signal },
  );
  if (!response.ok) throw new Error();
  return response.json();
}

export function Segments() {
  const cache = useQueryClient();
  const [draft, setDraft] = useState<Policy>();
  const query = useQuery({ queryKey, queryFn: ({ signal }) => defaults(undefined, signal) });
  const save = useMutation({
    mutationFn: (policy: Policy) => defaults(policy),
    onSuccess: (policy) => {
      cache.setQueryData(queryKey, policy);
      setDraft(undefined);
    },
  });
  const policy = draft ?? query.data;
  return (
    <section className="panel" id="skipping">
      <h2>片头片尾</h2>
      <p>自动识别剧集片段。首集保留会完整播放每季第 1 集，单独设置过的作品沿用原规则。</p>
      {policy ? (
        <Group align="end" mt="md">
          {(["opening", "ending"] as const).map((key) => (
            <Select
              key={key}
              label={key === "opening" ? "片头模式" : "片尾模式"}
              data={modes}
              value={policy[key]}
              disabled={save.isPending}
              allowDeselect={false}
              onChange={(value) => {
                if (value) {
                  save.reset();
                  setDraft({ ...policy, [key]: value });
                }
              }}
            />
          ))}
          <Button loading={save.isPending} disabled={!draft} onClick={() => save.mutate(policy)}>
            保存跳过设置
          </Button>
          {save.isSuccess && <p role="status">已保存跳过设置</p>}
          {save.isError && <p role="alert">保存失败，请重试。</p>}
        </Group>
      ) : query.isError ? (
        <Button variant="subtle" onClick={() => void query.refetch()}>
          重新读取跳过设置
        </Button>
      ) : (
        <p>正在读取设置…</p>
      )}
    </section>
  );
}
