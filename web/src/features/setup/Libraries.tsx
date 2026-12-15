import type { GetStatusResponse, Library } from "../../gen/mymedia/v1/system_pb";
import { labels } from "../tasks/taskLabels";
import { providers } from "../catalog/options";
import { Schedule } from "./Schedule";
import { Link } from "@tanstack/react-router";
import { useQuery } from "@tanstack/react-query";
import { Button, TextInput, NativeSelect, Textarea, Group, Stack } from "@mantine/core";
import { useForm } from "@mantine/form";
import { useState } from "react";
import { api } from "../../api/client";
import { message } from "./message";

const reservedKinds = [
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
export function Libraries({ data }: { data: GetStatusResponse }) {
  const root = data.mediaRoot;
  const state = useQuery({
    queryKey: ["libraries"],
    queryFn: () => api.listLibraries({}),
    refetchInterval: 30000,
  });
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState("");
  const form = useForm({
    mode: "uncontrolled",
    initialValues: { name: "", kind: "movie", provider: "local", language: "zh-CN", roots: "" },
    validate: {
      name: (v) => (v.trim() ? null : "请输入名称"),
      roots: (v) => (v.trim() ? null : "请填写目录"),
      language: (v) => (v.trim() ? null : "请填写语言"),
    },
  });
  async function scan(id: string) {
    try {
      setError("");
      await api.manageTask({ action: "scan", id, priority: 1 });
      setNotice("扫描已提交，可在任务页查看进度。");
    } catch (e) {
      setError(message(e));
    }
  }
  return (
    <>
      {state.isError ? (
        <p className="warn">读取媒体库失败，请检查数据库连接。</p>
      ) : (
        state.data && <Review data={data} libraries={state.data.libraries} />
      )}
      {!!state.data?.libraries.length && (
        <div className="libraryList">
          {state.data.libraries.map((l) => (
            <section key={l.id} className="library">
              <Link to="/options" search={{ library: l.id }} className="cover">
                <img src={"/art/" + l.kind + ".svg"} alt="" />
                <span>{l.name}</span>
              </Link>
              <div className="line">
                <div>
                  <p>
                    {[...kinds, ...reservedKinds].find((k) => k.value === l.kind)?.label} ·{" "}
                    {l.language}
                  </p>
                  {l.roots.map((r) => (
                    <p key={r} title={r}>
                      {r}
                      {l.unavailable.includes(r) && (
                        <span className="warn"> · 目录不可用，等待恢复</span>
                      )}
                    </p>
                  ))}
                </div>
                <Button color="cyan" variant="light" onClick={() => void scan(l.id)}>
                  扫描
                </Button>
              </div>
              <Schedule library={l} refresh={() => void state.refetch()} />
            </section>
          ))}
        </div>
      )}
      {notice && (
        <p className="ok" role="status">
          {notice}
        </p>
      )}
      <section className="panel" id="new-library">
        <form
          onSubmit={form.onSubmit(async (v) => {
            setBusy(true);
            setError("");
            setNotice("");
            try {
              await api.createLibrary({
                ...v,
                roots: v.roots
                  .split("\n")
                  .map((x) => x.trim())
                  .filter(Boolean),
              });
              form.reset();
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
            <h2>{state.data?.libraries.length ? "添加媒体库" : "02　创建媒体库"}</h2>
            <TextInput key={form.key("name")} label="媒体库名称" {...form.getInputProps("name")} />
            <div className="pair">
              <NativeSelect
                key={form.key("kind")}
                label="媒体类型"
                data={kinds}
                {...form.getInputProps("kind")}
              />
              <TextInput
                key={form.key("language")}
                label="元数据语言"
                {...form.getInputProps("language")}
              />
            </div>
            <NativeSelect
              key={form.key("provider")}
              label="采集来源"
              data={providers}
              description="可在入库管理中调整来源和排除规则。"
              {...form.getInputProps("provider")}
            />
            <Textarea
              key={form.key("roots")}
              label="媒体目录"
              autosize
              minRows={2}
              description={
                "每行一个服务端绝对路径，限于 " + root + " 下的可读目录。扫描只读，不会改动源文件。"
              }
              {...form.getInputProps("roots")}
            />
            {error && (
              <p role="alert" className="warn">
                {error}
              </p>
            )}
            <Group>
              <Button type="submit" color="cyan" loading={busy}>
                创建并扫描
              </Button>
              <Button
                variant="light"
                disabled={busy}
                onClick={async () => {
                  setBusy(true);
                  setError("");
                  setNotice("");
                  try {
                    const reply = await api.checkPaths({
                      roots: form
                        .getValues()
                        .roots.split("\n")
                        .map((x) => x.trim())
                        .filter(Boolean),
                    });
                    setNotice(reply.results.join(" / "));
                  } catch (e) {
                    setError(message(e));
                  } finally {
                    setBusy(false);
                  }
                }}
              >
                检查目录权限
              </Button>
            </Group>
          </Stack>
        </form>
      </section>
    </>
  );
}

function Review({ data, libraries }: { data: GetStatusResponse; libraries: Library[] }) {
  const services = useQuery({
    queryKey: ["services"],
    queryFn: () => api.services({ action: "list" }),
  });
  const saved = services.data?.services ?? [];
  const review = useQuery({
    queryKey: [
      "setupCheck",
      libraries.map(({ id, name, roots }) => [id, name, roots]),
      saved.map((s) => [s.provider, s.hasSecret]),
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
        if (provider === "tmdb" && !saved.some((s) => s.provider === "tmdb" && s.hasSecret))
          problems.push("缺少 TMDB 凭据，请在服务连接中填写或改用本地识别。");
        if (task?.status === "failed") problems.push(task.reason || "请在任务页查看失败原因。");
        rows.push({
          library,
          paths: paths.status === "fulfilled" ? paths.value.results : [],
          provider: providers.find((p) => p.value === provider)?.label ?? provider,
          scan: task ? labels[task.status] : "暂无近期记录",
          problems,
        });
      }
      return rows;
    },
  });
  const offline = libraries.filter((l) => l.unavailable.length).length;
  return (
    <section className="panel" aria-label="配置汇总">
      <Stack gap="md">
        <Group justify="space-between">
          <h2>配置汇总</h2>
          <Link to="/tasks" search={{ status: "all" }}>
            查看扫描进度
          </Link>
        </Group>
        <div className="pair">
          <div>
            <h3>{data.serverName} · PostgreSQL 已连接</h3>
            <p>{data.hardware}</p>
            <p className={data.diagnostics.includes("未检测到") ? "warn" : undefined}>
              {data.diagnostics}
            </p>
          </div>
          <div>
            <h3>缓存上限 {data.cacheGib} GiB</h3>
            <p>{data.cacheDir}</p>
          </div>
        </div>
        <div>
          <h3>
            {libraries.length} 个媒体库 · 最多同时扫描 {data.scanLimit} 个库
          </h3>
          {!libraries.length && (
            <p>在下方添加第一个媒体库。创建后自动扫描并采集资料，其他服务可稍后配置。</p>
          )}
          {!!offline && <p className="warn">{offline} 个库有目录不可用，请核对挂载。</p>}
          {services.isError ? (
            <p className="warn">读取服务配置失败，请刷新页面后重试。</p>
          ) : (
            <p>
              {services.isPending
                ? "正在读取服务配置…"
                : saved.length
                  ? "已保存服务 · " + saved.map((s) => s.provider).join("、")
                  : "尚未配置外部服务，可使用本地识别。"}
            </p>
          )}
        </div>
        {!!libraries.length && (
          <>
            <Group>
              <Button
                color="cyan"
                variant="light"
                disabled={!services.isSuccess}
                loading={review.isFetching}
                onClick={() => void review.refetch()}
              >
                核对媒体库配置
              </Button>
              <p>检查目录权限、采集来源和最近扫描，不连接外部服务。</p>
            </Group>
            {review.isError && (
              <p role="alert" className="warn">
                无法核对配置，请检查连接后重试。
              </p>
            )}
            {review.isSuccess &&
              !review.isFetching &&
              review.data.map((row) => (
                <div key={row.library.id}>
                  <h3>
                    {row.library.name} · {row.provider} · {row.library.language}
                  </h3>
                  <p>上次核对时的扫描状态 · {row.scan}</p>
                  {row.paths.map((path) => (
                    <p key={path}>{path}</p>
                  ))}
                  {row.problems.map((problem) => (
                    <p key={problem} className="warn">
                      {problem}
                    </p>
                  ))}
                </div>
              ))}
          </>
        )}
      </Stack>
    </section>
  );
}
