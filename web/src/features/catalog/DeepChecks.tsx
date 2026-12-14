import { useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { Button, Group, NativeSelect } from "@mantine/core";
import type { CatalogItem } from "../../gen/mymedia/v1/system_pb";
const labels = { queued: "等待", running: "检查中", failed: "未能完成检查", done: "已检查" };
type Result = {
  id: string;
  path: string;
  status: keyof typeof labels;
  due: string;
  stale: boolean;
  findings: { kind: string; at: number }[];
};
export function DeepChecks({ library, item }: { library: string; item?: CatalogItem }) {
  const [open, expand] = useState(false);
  const [delay, choose] = useState("0");
  const [notice, notify] = useState("");
  const base = "/manage/deep/" + library;
  const checks = useQuery({
    queryKey: ["deep", library],
    enabled: open,
    refetchInterval: open ? 5000 : false,
    queryFn: async ({ signal }): Promise<Result[]> => {
      const r = await fetch(base, { signal });
      if (!r.ok) throw new Error();
      return r.json();
    },
  });
  async function schedule() {
    if (!item) return;
    try {
      const r = await fetch(base, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          item: item.id,
          revision: Number(item.revision),
          delay: Number(delay),
        }),
      });
      if (!r.ok) throw new Error(await r.text());
      notify("已加入深检队列。");
      void checks.refetch();
    } catch (e) {
      notify(String(e));
    }
  }
  return (
    <details onToggle={(e) => expand(e.currentTarget.open)}>
      <summary>全片深检</summary>
      <p>
        逐个解码首条视频和音频，仅标记可疑片段。播放时让出资源，空闲后从头重检。最多显示近期 100
        条。
      </p>
      {item ? (
        <>
          <p>{item.path}</p>
          <Group align="end">
            <NativeSelect
              label="深检时间"
              data={[
                { value: "0", label: "空闲时" },
                { value: "60", label: "1 小时后" },
                { value: "360", label: "6 小时后" },
              ]}
              value={delay}
              onChange={(e) => choose(e.currentTarget.value)}
            />
            <Button variant="light" onClick={() => void schedule()}>
              提交深检
            </Button>
          </Group>
        </>
      ) : (
        <p>请勾选一个版本提交检查。</p>
      )}
      <p role="status">{notice}</p>
      {checks.isError && <p role="alert">读取深检结果失败</p>}
      {checks.data?.map((r) => (
        <article key={r.id}>
          <strong>{r.stale ? "文件已变化" : labels[r.status]}</strong> ·{" "}
          {new Date(r.due).toLocaleString()}
          <p>{r.path}</p>
          {!r.stale &&
            r.findings.map((f, i) => (
              <span key={i}>
                {f.kind} {f.at.toFixed(1)} 秒　
              </span>
            ))}
          {!r.stale && r.findings.length >= 500 && <p>仅保留前 500 个时间点</p>}
        </article>
      ))}
    </details>
  );
}
