import {
  Button,
  Checkbox,
  Group,
  Select,
  Stack,
  Text,
  TextInput,
  Tabs,
  Pagination,
  Badge,
} from "@mantine/core";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";

type RecordItem = {
  id: string;
  series: string;
  season: string;
  episode: string;
  issues: string;
  revision: number;
  bangumi_episode?: number;
  targets?: { id: number; season: number; episode: number }[];
};
type Library = {
  id: string;
  name: string;
  roots: string[];
  rule?: { source: string; target: string; action: string };
};
type Data = {
  settings: { ordered: boolean; sync_due: string; ratings_due: string };
  release?: { revision: string; episodes: number; synced_at: string };
  logs?: { id: number; created: string; source: string; result: string }[];
  count: number;
  originals: number;
  quality?: RecordItem[];
  libraries?: Library[];
  attempts?: { series: string; season: string; episode: string; result: string; updated: string }[];
  notices?: {
    id: number;
    created: string;
    category: string;
    library: string;
    status: string;
    reason: string;
    error: string;
    attempts: number;
  }[];
};
type Command = Record<string, string | number | boolean>;
type Send = (command: Command) => void;
const when = (time: string) => new Date(time).toLocaleString("zh-CN");
async function request(path: string, command?: Command) {
  const response = await fetch(
    "/manage/maintenance" + path,
    command
      ? {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify(command),
        }
      : { cache: "no-store" },
  );
  if (!response.ok) throw new Error((await response.text()) || "维护信息暂时不可用");
  return response.json();
}
function Issue({ item, send }: { item: RecordItem; send: Send }) {
  const [bid, setBid] = useState(String(item.bangumi_episode ?? ""));
  const [air, setAir] = useState("");
  const key = { id: item.id, revision: item.revision };
  return (
    <details>
      <summary>
        {item.series} · S{item.season} E{item.episode}　
        <Badge variant="light" color={item.issues === "日文原文" ? "teal" : "orange"}>
          {item.issues}
        </Badge>
      </summary>
      <Stack gap="xs" my="sm">
        <Group>
          <Text size="sm">
            Bangumi {item.bangumi_episode ?? "未绑定"} · TMDB{" "}
            {item.targets?.map((t) => t.id + " S" + t.season + " E" + t.episode).join("、") ||
              "无对应分集"}
          </Text>
          <Button
            variant="light"
            size="compact-sm"
            onClick={() => send({ ...key, action: "refresh" })}
          >
            重新采集
          </Button>
        </Group>
        <Group align="end">
          <TextInput
            label="Bangumi 分集 ID"
            value={bid}
            onChange={(e) => setBid(e.currentTarget.value)}
          />
          <TextInput
            type="date"
            label="TMDB 播出日期"
            value={air}
            onChange={(e) => setAir(e.currentTarget.value)}
          />
          <Button
            disabled={!air || !/^\d+$/.test(bid)}
            onClick={() => send({ ...key, action: "identify", bid, air })}
          >
            替换映射并采集
          </Button>
        </Group>
      </Stack>
    </details>
  );
}
function Rule({ library: l, send }: { library: Library; send: Send }) {
  const [source, from] = useState<string | null>(l.rule?.source ?? null);
  const [target, to] = useState<string | null>(l.rule?.target ?? null);
  const [mode, setMode] = useState<string | null>(l.rule?.action ?? "link");
  return (
    <Stack gap="xs">
      <Group>
        <b>{l.name}</b>
        <Badge variant="light">{l.rule ? "已启用" : "关闭"}</Badge>
        {l.rule && (
          <Button
            size="compact-xs"
            variant="subtle"
            onClick={() => send({ action: "disable", id: l.id })}
          >
            停用
          </Button>
        )}
      </Group>
      {l.roots.length < 2 ? (
        <Text size="sm" c="dimmed">
          添加第二个根目录后可设置自动整理。
        </Text>
      ) : (
        <Group align="end">
          <Select label="下载目录" data={l.roots} value={source} onChange={from} />
          <Select
            label="整理到"
            data={l.roots.filter((r) => r !== source)}
            value={target}
            onChange={to}
          />
          <Select
            label="方式"
            data={[
              { value: "link", label: "硬链接" },
              { value: "copy", label: "复制" },
            ]}
            value={mode}
            onChange={setMode}
          />
          <Button
            disabled={!source || !target || source === target || !mode}
            onClick={() =>
              source && target && mode && send({ action: "rule", id: l.id, source, target, mode })
            }
          >
            保存并启用
          </Button>
        </Group>
      )}
    </Stack>
  );
}
export function Maintenance() {
  const [open, setOpen] = useState(false);
  const [issue, setIssue] = useState("");
  const [page, setPage] = useState(1);
  const client = useQueryClient();
  const query = useQuery<Data>({
    queryKey: ["maintenance", issue, page],
    enabled: open,
    queryFn: () => request("?offset=" + (page - 1) * 30 + "&issue=" + encodeURIComponent(issue)),
    refetchInterval: open ? 30000 : false,
  });
  const update = useMutation({
    mutationFn: (command: Command) => request("", command),
    onSuccess: () => client.invalidateQueries({ queryKey: ["maintenance"] }),
  });
  const data = query.data;
  const send = update.mutate;
  return (
    <details className="panel" onToggle={(event) => setOpen(event.currentTarget.open)}>
      <summary>服务维护</summary>
      {query.isError && <Text c="red">维护信息暂时不可用</Text>}
      {open && data && (
        <Stack mt="md">
          <Tabs defaultValue="quality">
            <Tabs.List>
              <Tabs.Tab value="quality">资料核查 · {data.count}</Tabs.Tab>
              <Tabs.Tab value="sync">映射与评分</Tabs.Tab>
              <Tabs.Tab value="rules">执行规则</Tabs.Tab>
              <Tabs.Tab value="notice">通知历史</Tabs.Tab>
            </Tabs.List>
            <Tabs.Panel value="quality" pt="md">
              <Stack gap="sm">
                <Group>
                  <Select
                    aria-label="核查类型"
                    placeholder="全部问题"
                    clearable
                    data={[
                      "映射冲突",
                      "跨季重复",
                      "日期不符",
                      "非中文",
                      "日文原文",
                      "缺标题",
                      "缺简介",
                      "缺剧照",
                      "缺播出日期",
                    ]}
                    value={issue || null}
                    onChange={(v) => {
                      setPage(1);
                      setIssue(v ?? "");
                    }}
                  />
                  <Button variant="subtle" onClick={() => query.refetch()}>
                    刷新结果
                  </Button>
                </Group>
                {data.originals > 0 && (
                  <Text size="sm" c="dimmed">
                    有 {data.originals} 个文件使用日文原文。后续采集到中文会自动补上。
                  </Text>
                )}
                {data.quality?.map((item) => (
                  <Issue key={item.id + "-" + item.revision} item={item} send={send} />
                ))}
                {!data.count && <Text c="dimmed">未发现符合条件的问题</Text>}
                {data.count > 30 && (
                  <Pagination total={Math.ceil(data.count / 30)} value={page} onChange={setPage} />
                )}
              </Stack>
            </Tabs.Panel>
            <Tabs.Panel value="sync" pt="md">
              <Stack>
                <Group>
                  <b>Bangumi → TMDB</b>
                  <Text size="sm" title={data.release?.revision}>
                    {data.release
                      ? data.release.revision.slice(0, 10) +
                        " · " +
                        data.release.episodes +
                        " 集 · " +
                        when(data.release.synced_at)
                      : "尚未同步"}
                  </Text>
                  <Button
                    variant="light"
                    size="compact-sm"
                    onClick={() => send({ action: "sync" })}
                  >
                    同步映射
                  </Button>
                </Group>
                <Group>
                  <b>IMDb</b>
                  <Text size="sm">每周更新已有 IMDb 编号的评分和票数</Text>
                  <Button
                    variant="light"
                    size="compact-sm"
                    onClick={() => send({ action: "ratings" })}
                  >
                    更新评分
                  </Button>
                </Group>
                {data.logs?.map((log) => (
                  <Text size="sm" key={log.id}>
                    {when(log.created)} · {log.source} · {log.result}
                  </Text>
                ))}
              </Stack>
            </Tabs.Panel>
            <Tabs.Panel value="rules" pt="md">
              <Stack>
                <Checkbox
                  label="同一文件依次执行元数据、字幕、片段分析、深度检查"
                  checked={data.settings.ordered}
                  onChange={(e) => send({ action: "ordered", enabled: e.currentTarget.checked })}
                />
                <Text size="sm" c="dimmed">
                  只等待已创建的前置任务。失败或暂停时，后续任务会等待。
                </Text>
                <b>自动整理</b>
                <Text size="sm">
                  仅处理启用后新增且已完成采集的文件。遇到下载器占用或目标冲突时暂缓，保留源文件。
                </Text>
                {data.libraries?.map((l) => (
                  <Rule key={l.id} library={l} send={send} />
                ))}
                {data.attempts?.map((a) => (
                  <Text size="sm" key={a.updated}>
                    {a.series} S{a.season} E{a.episode} · {a.result}
                  </Text>
                ))}
              </Stack>
            </Tabs.Panel>
            <Tabs.Panel value="notice" pt="md">
              <Stack gap="xs">
                {data.notices?.map((n) => (
                  <Group key={n.id}>
                    <Text size="sm">
                      {when(n.created)} · {n.library} · {n.category} · {n.reason}
                    </Text>
                    <Badge variant="light">{n.status}</Badge>
                    <Text size="sm">{n.error}</Text>
                    {n.status === "发送失败" && (
                      <Button size="compact-xs" onClick={() => send({ action: "retry", id: n.id })}>
                        重发
                      </Button>
                    )}
                  </Group>
                )) ?? "暂无通知"}
              </Stack>
            </Tabs.Panel>
          </Tabs>
          {update.isError ? (
            <Text role="alert" c="red">
              {update.error.message}
            </Text>
          ) : (
            update.isSuccess && (
              <Text size="sm" role="status">
                请求已受理
              </Text>
            )
          )}
        </Stack>
      )}
    </details>
  );
}
