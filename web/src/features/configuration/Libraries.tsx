import { LibraryArtwork } from "../libraries/LibraryArtwork";
import {
  ArrowUpRight,
  Folder,
  Settings2,
  ScanLine,
  Server,
  HardDrive,
  Plug,
  FolderCheck,
} from "lucide-react";
import { languageOptions } from "../libraries/languages";
import { DirectoryPicker } from "../libraries/DirectoryPicker";
import type { GetStatusResponse, Library } from "../../gen/mymedia/v1/system_pb";
import { labels } from "../common/taskLabels";
import { LibrarySettings } from "../libraries/LibrarySettings";
import { localOnly, providers } from "../libraries/options";
import { Panel } from "../ui/Panel";
import { Notice } from "../ui/Notice";
import { Schedule } from "./Schedule";
import { Link } from "@tanstack/react-router";
import { useQuery } from "@tanstack/react-query";
import { Button, Modal, TextInput, Select, Group, Stack } from "@mantine/core";
import { useForm } from "@mantine/form";
import { useState } from "react";
import { api } from "../../api/client";
import { localMediaOptions } from "../../api/localMedia";
import { message } from "../common/message";

const localKinds = [
  { value: "music", label: "音乐" },
  { value: "novel", label: "小说" },
  { value: "comic", label: "漫画" },
];
const kinds = [
  { value: "movie", label: "电影" },
  { value: "series", label: "电视剧" },
  { value: "anime", label: "番剧" },
  { value: "documentary", label: "纪录片" },
];
export function Libraries() {
  const enabled = useQuery(localMediaOptions).data;
  const [editing, setEditing] = useState<Library>();
  const [roots, setRoots] = useState<string[]>([]);
  const state = useQuery({
    queryKey: ["libraries"],
    queryFn: () => api.listLibraries({}),
    refetchInterval: 30000,
  });
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState("");
  const form = useForm({
    mode: "controlled",
    initialValues: { name: "", kind: "movie", provider: "auto", language: "zh-CN" },
    validate: {
      name: (v) => (v.trim() ? null : "请输入名称"),
      language: (v) => (v.trim() ? null : "请填写语言"),
    },
  });
  async function scan(id: string) {
    try {
      setError("");
      setNotice("");
      await api.manageTask({ action: "scan", id });
      setNotice("扫描已提交，可在概览页查看进度。");
    } catch (e) {
      setError(message(e));
    }
  }
  return (
    <>
      {state.isError && <Notice kind="error">读取媒体库失败，请检查数据库连接。</Notice>}
      {!!state.data?.libraries.length && (
        <div className="libraryList">
          {state.data.libraries.map((l) => (
            <section key={l.id} className="libraryTile">
              <Link
                to="/catalog"
                aria-label={l.name}
                search={{ library: l.id }}
                className="shelfLink"
              >
                <LibraryArtwork lib={l} />
                <div>
                  <h2>{l.name}</h2>
                  <p>
                    {[
                      [...kinds, ...localKinds].find((k) => k.value === l.kind)?.label,
                      languageOptions(l.language)
                        .find((k) => k.value === l.language)
                        ?.label.split("（")[0],
                    ]
                      .filter((x) => x && x !== l.name)
                      .join(" · ")}
                  </p>
                  {l.roots.map((r) => (
                    <p key={r} title={r}>
                      <Folder size={15} /> {r}
                      {l.unavailable.includes(r) && <span className="warn"> · 目录不可用</span>}
                    </p>
                  ))}
                </div>
              </Link>
              <Schedule library={l} refresh={() => void state.refetch()} />
              <Group gap="xs">
                {!localOnly(l.kind) && (
                  <Button
                    variant="default"
                    leftSection={<Settings2 size={16} />}
                    onClick={() => setEditing(l)}
                  >
                    管理本库
                  </Button>
                )}
                <Button leftSection={<ScanLine size={16} />} onClick={() => void scan(l.id)}>
                  扫描
                </Button>
              </Group>
            </section>
          ))}
        </div>
      )}
      {editing && (
        <Modal
          opened
          centered
          closeOnEscape={false}
          radius="lg"
          padding="xl"
          size="min(1040px, 94vw)"
          onClose={() => setEditing(undefined)}
          title={<strong style={{ fontSize: 21 }}>管理媒体库 · {editing.name}</strong>}
          closeButtonProps={{ "aria-label": "关闭" }}
        >
          <LibrarySettings key={editing.id} lib={editing} />
        </Modal>
      )}
      {notice && <Notice kind="success">{notice}</Notice>}
      <section className="panel" id="new-library">
        <form
          onSubmit={form.onSubmit(async (v) => {
            setBusy(true);
            setError("");
            setNotice("");
            try {
              await api.createLibrary({
                ...v,
                provider: localOnly(v.kind) ? "local" : v.provider,
                roots,
              });
              form.reset();
              setRoots([]);
              await state.refetch();
              setNotice("媒体库已创建，首次扫描已排队。");
            } catch (e) {
              setError(message(e));
            } finally {
              setBusy(false);
            }
          })}
        >
          <Stack>
            <h2>{state.data?.libraries.length ? "添加媒体库" : "创建媒体库"}</h2>
            <TextInput
              key={form.key("name")}
              label="媒体库标题"
              {...form.getInputProps("name")}
              id="media-library-title"
              name="media-library-title"
              autoComplete="off"
            />
            <div className="pair">
              <Select
                key={form.key("kind")}
                label="媒体类型"
                allowDeselect={false}
                data={enabled ? [...kinds, ...localKinds] : kinds}
                {...form.getInputProps("kind")}
              />
              <Select
                data={languageOptions("zh-CN")}
                key={form.key("language")}
                label="元数据语言"
                {...form.getInputProps("language")}
              />
            </div>
            <DirectoryPicker value={roots} onChange={setRoots} kind={form.values.kind} />
            {error && <Notice kind="error">{error}</Notice>}
            <Group>
              <Button type="submit" disabled={!roots.length} loading={busy}>
                创建并扫描
              </Button>
            </Group>
          </Stack>
        </form>
      </section>
    </>
  );
}

export function Review({ data, libraries }: { data: GetStatusResponse; libraries: Library[] }) {
  const services = useQuery({
    queryKey: ["services"],
    queryFn: () => api.services({ action: "list" }),
  });
  const configured = services.data?.services ?? [];
  const review = useQuery({
    queryKey: [
      "setupCheck",
      libraries.map(({ id, name, roots }) => [id, name, roots]),
      configured.map((s) => [s.provider, s.hasSecret]),
    ],
    enabled: false,
    retry: false,
    gcTime: 0,
    queryFn: async ({ signal }) => {
      const options = { signal, timeoutMs: 10000 };
      const { tasks } = await api.listTasks({}, options);
      const rows = [];
      // Limit filesystem probes to one library at a time, even on a large NAS.
      for (const library of libraries) {
        signal.throwIfAborted();
        const [paths, rules] = await Promise.allSettled([
          api.checkPaths({ roots: library.roots }, options),
          api.scanRules({ libraryId: library.id, action: "get" }, options),
        ]);
        const task = tasks.find((t) => t.library === library.name);
        const provider = rules.status === "fulfilled" ? rules.value.rules?.provider : undefined;
        const problems = [];
        if (paths.status === "rejected") problems.push("目录检查失败，请核对挂载和读取权限。");
        if (!provider) problems.push("无法读取采集来源，请重试。");
        if (
          provider === "tmdb" &&
          !configured.some(
            (s) => (s.provider === "tmdb" && s.hasSecret) || s.provider === "metadata",
          )
        )
          problems.push("缺少 TMDB 凭据，请设置 MYMEDIA_TMDB_API_KEY。");
        if (task?.status === "failed") problems.push(task.reason || "请在概览页查看失败原因。");
        rows.push({
          library,
          paths: paths.status === "fulfilled" ? paths.value.results : [],
          provider:
            provider === "auto"
              ? "按字段自动补全"
              : (providers.find((p) => p.value === provider)?.label ?? provider),
          status: task?.status,
          problems,
        });
      }
      return rows;
    },
  });
  const offline = libraries.filter((l) => l.unavailable.length).length;
  return (
    <Panel
      id="review"
      title="配置汇总"
      actions={
        <Link to="/">
          查看扫描进度 <ArrowUpRight size={16} aria-hidden />
        </Link>
      }
    >
      <div className="systemFacts">
        <div>
          <Server aria-hidden />
          <h3>{data.serverName}</h3>
          <p className="ok">PostgreSQL 已连接</p>
          <p>{data.hardware}</p>
          <p className={data.missingTools?.length ? "warn" : undefined}>{data.diagnostics}</p>
        </div>
        <div>
          <HardDrive aria-hidden />
          <h3>缓存上限 {data.cacheGib} GiB</h3>
          <p>{data.cacheDir}</p>
        </div>
        <div>
          <Plug aria-hidden />
          <h3>外部服务</h3>
          {services.isError ? (
            <Notice kind="error">读取服务配置失败，请刷新页面后重试。</Notice>
          ) : (
            <p>
              {services.isPending
                ? "正在读取服务配置…"
                : configured.length
                  ? "已配置服务 · " + configured.map((s) => s.provider).join("、")
                  : "未配置外部服务，公开资料仍可自动匹配。"}
            </p>
          )}
        </div>
      </div>
      <div className="reviewHead">
        <div>
          <h3>媒体库检查 · {libraries.length}</h3>
          <p>
            {libraries.length
              ? "核对目录权限、采集来源和最近一次扫描，不连接外部服务。"
              : "可在媒体库页面添加第一个媒体库。"}
          </p>
          {!!offline && (
            <Notice kind="warning">{offline} 个库有目录不可用，请核对挂载和读写权限。</Notice>
          )}
        </div>
        {!!libraries.length && (
          <Button
            variant="default"
            leftSection={<FolderCheck size={17} aria-hidden />}
            disabled={!services.isSuccess}
            loading={review.isFetching}
            onClick={() => void review.refetch()}
          >
            核对媒体库配置
          </Button>
        )}
      </div>
      {review.isError && <Notice kind="error">无法核对配置，请检查连接后重试。</Notice>}
      {review.isSuccess && !review.isFetching && (
        <div aria-live="polite">
          {review.data.map((row) => (
            <div key={row.library.id} className="reviewRow">
              <div>
                <h3>{row.library.name}</h3>
                {row.paths.map((path) => (
                  <p key={path}>{path}</p>
                ))}
              </div>
              <div className="reviewSource">
                {row.provider ?? "来源未知"} · {row.library.language}
              </div>
              <span title="上次核对时的扫描状态" className="reviewStatus" data-status={row.status}>
                {row.status ? labels[row.status] : "暂无近期记录"}
              </span>
              {row.problems.map((problem) => (
                <Notice key={problem} kind="error">
                  {problem}
                </Notice>
              ))}
            </div>
          ))}
        </div>
      )}
    </Panel>
  );
}
