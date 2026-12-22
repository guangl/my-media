import { useState } from "react";
import { useQuery } from "@tanstack/react-query";
import {
  Badge,
  Button,
  Checkbox,
  Drawer,
  Group,
  Select,
  Stack,
  Textarea,
  TextInput,
} from "@mantine/core";
import type { CatalogItem, Library } from "../../gen/mymedia/v1/system_pb";
import { providers } from "../catalog/options";
import { call, kinds, lines, request, selected, states } from "./model";
import { SnapshotView } from "./SnapshotView";
import type { Entry, Hit, Job, Kind, Snapshot, Work } from "./model";
import "./harvest.css";

const parts = {
  metadata: "作品 JSON",
  raw: "来源 JSON",
  nfo: "NFO",
  synopsis: "简介",
  credits: "演职员",
  ratings: "评分",
  episodes: "分集",
  poster: "海报",
  backdrop: "背景",
  stills: "剧照和截图",
};
const roles = { actor: "演员", director: "导演", voice: "配音", writer: "编剧", crew: "其他幕后" };
const actions: Record<string, string> = {
  pause: "暂停",
  resume: "继续",
  retry: "重试",
  cancel: "取消",
};
const controls: Record<string, string[]> = {
  queued: ["pause", "cancel"],
  running: ["pause", "cancel"],
  failed: ["retry", "cancel"],
  paused: ["resume", "cancel"],
  review: ["cancel"],
};
type Props = { lib: Library; selection: CatalogItem[]; done: () => void };
type SearchResult = { candidates: Hit[]; notes: string[] };

export function Harvest(props: Props) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <Button variant="light" onClick={() => setOpen(true)}>
        元数据采集
      </Button>
      <Drawer
        opened={open}
        onClose={() => setOpen(false)}
        title={"元数据采集 · " + props.lib.name}
        size="min(850px, 100vw)"
        padding="lg"
      >
        {open && <HarvestDesk {...props} />}
      </Drawer>
    </>
  );
}

export function HarvestDesk({ lib, selection, done }: Props) {
  const [tab, setTab] = useState("新增采集");
  const [kind, setKind] = useState<Kind>(
    lib.roots.some((root) => root.endsWith("/.private-video"))
      ? "av"
      : lib.kind === "movie" || lib.kind === "documentary"
        ? "movie"
        : "series",
  );
  const [langs, setLangs] = useState(lib.language || "zh-CN");
  const [ai, setAi] = useState(false);
  const [input, setInput] = useState("");
  const [missing, setMissing] = useState("");
  const [source, setSource] = useState("");
  const [notice, setNotice] = useState("");
  const [busy, setBusy] = useState(false);
  const [preview, setPreview] = useState<Work[]>([]);
  const [omit, setOmit] = useState<number[]>([]);
  const [find, setFind] = useState("");
  const [batch, setBatch] = useState("");
  const [q, setQ] = useState("");
  const [status, setStatus] = useState("");
  const [type, setType] = useState("");
  const [language, setLanguage] = useState("");
  const [offset, setOffset] = useState(0);
  const [checked, setChecked] = useState<Job[]>([]);
  const [opened, setCurrent] = useState<Job>();
  const [record, setRecord] = useState<Snapshot>();
  const [term, setTerm] = useState("");
  const [hits, setHits] = useState<Hit[]>([]);
  const [provider, setProvider] = useState("tmdb");
  const [external, setExternal] = useState("");
  const [replace, setReplace] = useState(false);
  const [autoExport, setAutoExport] = useState(false);
  const [flags, setFlags] = useState([
    "metadata",
    "raw",
    "nfo",
    "synopsis",
    "ratings",
    "episodes",
    "credits",
  ]);
  const [portraits, setPortraits] = useState<string[]>([]);
  const [prefix, setPrefix] = useState("");
  const [directory, setDirectory] = useState("{title} ({year})");
  const config = useQuery({
    queryKey: ["harvest-settings", lib.id],
    queryFn: () => call<{ ai: boolean; translation: boolean }>(lib.id, "settings"),
  });
  const filters = { batch, q, status, kind: type, language, offset };
  const jobs = useQuery({
    queryKey: ["harvest", lib.id, filters],
    queryFn: () => call<Job[]>(lib.id, "list", filters),
    enabled: tab === "批次与历史",
    refetchInterval: 3000,
  });
  const rows = jobs.data ?? [];
  const current = rows.find((job) => job.id === opened?.id) ?? opened;
  const total = rows[0]?.total ?? 0;
  const languages = langs.split(/[ ,，]+/).filter(Boolean);
  const visible = preview
    .map((work, i) => ({ work, i }))
    .filter(({ work }) =>
      [work.query, ...(work.source_files ?? [])].some((s) =>
        s.toLowerCase().includes(find.toLowerCase()),
      ),
    );
  const run = async (fn: () => Promise<void>) => {
    setBusy(true);
    setNotice("");
    try {
      await fn();
    } catch (e) {
      setNotice(e instanceof Error ? e.message : "请求失败");
    } finally {
      setBusy(false);
    }
  };
  function show(values: Work[]) {
    setPreview(values);
    setFind("");
    setOmit([]);
  }
  function history(id = "") {
    setTab("批次与历史");
    setOffset(0);
    setBatch(id);
    setChecked([]);
    setCurrent(undefined);
    setStatus("");
    setType("");
    setQ("");
    setLanguage("");
  }
  async function change(action: string, args: object) {
    const result = await call<{ count: number }>(lib.id, action, args);
    setNotice(result.count ? "已更新 " + result.count + " 条" : "没有符合条件的条目");
    setCurrent(undefined);
    setChecked([]);
    await jobs.refetch();
    if (action === "apply") done();
  }
  function exportOptions() {
    return { ...Object.fromEntries(flags.map((f) => [f, true])), portraits, directory, prefix };
  }
  async function submit() {
    const items = preview
      .filter((_, i) => !omit.includes(i))
      .map((w) => ({
        ...w,
        languages,
        provider: w.provider || (w.kind !== "av" && source ? source : undefined),
        ai: ai && w.kind !== "av",
        export: autoExport ? exportOptions() : undefined,
      }));
    const result = await call<{ batch: string; count: number }>(lib.id, "submit", { items });
    history(result.batch);
    setNotice("已提交 " + result.count + " 部作品");
    show([]);
    setInput("");
  }
  async function open(job: Job) {
    setRecord(undefined);
    setCurrent(job);
    setHits(job.candidates);
    setTerm(job.request.query);
    setProvider(job.request.provider || "tmdb");
    setExternal("");
    setReplace(false);
    if (job.status === "done") setRecord(await call<Snapshot>(lib.id, "detail", { id: job.id }));
  }
  const correction = (p: string, id: string) =>
    change("correct", {
      id: current?.id,
      ids: current ? [] : checked.map((j) => j.id),
      provider: p,
      external: id,
    });
  const exportIds = async (ids: string[]) => {
    const options = exportOptions();
    const response = await request(lib.id, "export", { ids, options });
    const link = document.createElement("a");
    link.download = "MyMedia.zip";
    link.href = URL.createObjectURL(await response.blob());
    link.click();
    setTimeout(() => URL.revokeObjectURL(link.href), 60000);
  };
  const choose = (values: string[], set: (v: string[]) => void, labels: Record<string, string>) => (
    <Group gap="sm">
      {Object.entries(labels).map(([id, title]) => (
        <Checkbox
          key={id}
          label={title}
          checked={values.includes(id)}
          onChange={(e) =>
            set(e.currentTarget.checked ? [...values, id] : values.filter((v) => v !== id))
          }
        />
      ))}
    </Group>
  );
  const corrections = (
    <Group align="end">
      <Select
        label="指定来源"
        data={providers.slice(1)}
        value={provider}
        onChange={(next) => setProvider(next ?? "")}
      />
      <TextInput label="外部 ID" value={external} onChange={(e) => setExternal(e.target.value)} />
      <Button
        disabled={!external || busy}
        onClick={() => run(() => correction(provider, external))}
      >
        确认纠正
      </Button>
    </Group>
  );
  const exports = (
    <details>
      <summary>导出内容与命名</summary>
      <Stack gap="sm">
        {choose(flags, setFlags, parts)}
        <b>人物头像</b>
        {choose(portraits, setPortraits, roles)}
        <Group grow>
          <TextInput
            label="作品目录"
            value={directory}
            onChange={(e) => setDirectory(e.target.value)}
          />
          <TextInput
            label="文件名前缀"
            value={prefix}
            onChange={(e) => setPrefix(e.target.value)}
          />
        </Group>
        <small>
          {
            "支持 {title}、{year}、{id}、{type}、{row}。前缀含 {seasonFormat} 或 {episodeFormat} 时，勾选作品 JSON 和分集可单独导出分集 JSON，例如 {title} S{seasonFormat}E{episodeFormat}。图片需要从来源下载，失败清单见 files.json。"
          }
        </small>
      </Stack>
    </details>
  );
  return (
    <Stack className="harvest" gap="md">
      <Group gap="xs">
        {["新增采集", "批次与历史"].map((t) => (
          <Button
            key={t}
            variant={tab === t ? "filled" : "subtle"}
            onClick={() => {
              setNotice("");
              if (t === "新增采集") setTab(t);
              else history();
            }}
          >
            {t}
          </Button>
        ))}
      </Group>
      {notice && <div role="status">{notice}</div>}
      {tab === "新增采集" ? (
        <>
          <Group grow align="end">
            <Select
              label="默认类型"
              value={kind}
              data={Object.entries(kinds).map(([value, label]) => ({ value, label }))}
              onChange={(next) => setKind((next ?? "") as Kind)}
            />
            <Select
              label="影视来源"
              value={source}
              onChange={(next) => setSource(next ?? "")}
              data={[{ value: "", label: "全部来源" }, ...providers.slice(1)]}
            />
            <TextInput
              label="语言（首项优先）"
              value={langs}
              onChange={(e) => setLangs(e.target.value)}
            />
          </Group>
          <small>
            最多 8 种语言，用逗号分隔。
            {config.data?.translation
              ? "将缺失译文发送给已配置的翻译服务。"
              : "未配置翻译服务，使用来源译文及原文。"}{" "}
            番号会查询 R18.dev、JAVDatabase 和 JavDB。
          </small>
          <Group>
            {config.data?.ai && (
              <Checkbox
                label="允许 AI 用片名、年份和候选消歧"
                checked={ai}
                onChange={(e) => setAi(e.target.checked)}
              />
            )}
            {["tmdb", "bangumi"].includes(source) && (
              <Button
                variant="subtle"
                size="xs"
                onClick={() =>
                  run(async () => {
                    await call(lib.id, "validate", { provider: source });
                    setNotice("已验证保存的凭据");
                  })
                }
              >
                验证来源凭据
              </Button>
            )}
          </Group>
          <Group align="end">
            <Select
              label="从当前媒体库筛选"
              value={missing}
              onChange={(next) => setMissing(next ?? "")}
              data={[
                { value: "", label: "所有可用文件" },
                { value: "unmatched", label: "未匹配" },
                { value: "poster", label: "缺少海报" },
                { value: "summary", label: "缺少简介" },
                { value: "episode", label: "缺少分集简介" },
              ]}
            />
            <Button
              disabled={busy}
              variant="light"
              onClick={() =>
                run(async () => {
                  const entries = await call<Entry[]>(lib.id, "library", { missing });
                  if (entries.length > 30000)
                    throw new Error("超过 30,000 个文件，请在片库中缩小选择范围。");
                  const works = selected(entries, kind);
                  show(works);
                  setNotice("找到 " + works.length + " 部作品，共 " + entries.length + " 个文件");
                })
              }
            >
              预览片库
            </Button>
          </Group>
          <Textarea
            label="每行一部作品"
            minRows={4}
            value={input}
            placeholder={"电影：寄生虫 (2019)\n剧集：Dark\ntmdb:496243"}
            onChange={(e) => setInput(e.currentTarget.value)}
          />
          <Group>
            <Button
              variant="light"
              disabled={!input.trim()}
              onClick={() => show(lines(input, kind))}
            >
              预览清单
            </Button>
            <Button
              variant="light"
              disabled={!selection.length}
              onClick={() => show(selected(selection, kind))}
            >
              使用库内所选 ({selection.length})
            </Button>
            <label className="folder">
              选择文件夹
              <input
                type="file"
                multiple
                ref={(el) => el?.setAttribute("webkitdirectory", "")}
                onChange={(e) => {
                  const paths = Array.from(e.target.files ?? [], (f) => f.webkitRelativePath);
                  e.target.value = "";
                  void run(async () => {
                    const r = await call<{
                      works: Work[];
                      skipped: number;
                      unrecognized: string[];
                    }>(lib.id, "preview", { paths });
                    show(r.works);
                    setNotice("已跳过 " + r.skipped + " 个文件 " + r.unrecognized.join("、"));
                  });
                }}
              />
            </label>
          </Group>
          <small>
            文件夹只提交相对文件名。库内所选会沿用已有匹配。关闭面板后，已提交的任务继续执行。
          </small>
          <Checkbox
            label="采集完成后自动保存到服务端数据目录"
            checked={autoExport}
            onChange={(e) => setAutoExport(e.target.checked)}
          />
          {autoExport && exports}
          {preview.length > 0 && (
            <>
              <Group justify="space-between">
                <b>
                  已选 {preview.length - omit.length} / {preview.length} 部
                </b>
                <Button size="xs" variant="subtle" onClick={() => setOmit([])}>
                  全选
                </Button>
                <Button
                  size="xs"
                  variant="subtle"
                  onClick={() =>
                    setOmit(preview.map((_, i) => i).filter((i) => !visible.some((v) => v.i === i)))
                  }
                >
                  仅选当前结果
                </Button>
              </Group>
              <TextInput
                placeholder="查找片名或文件"
                value={find}
                onChange={(e) => setFind(e.target.value)}
              />
              <section>
                {visible.map(({ work: w, i }) => (
                  <article key={i}>
                    <Checkbox
                      label={kinds[w.kind] + " · " + w.query}
                      checked={!omit.includes(i)}
                      onChange={(e) =>
                        setOmit(e.target.checked ? omit.filter((x) => x !== i) : [...omit, i])
                      }
                    />
                    {!!w.source_files?.length && (
                      <details>
                        <summary>{w.source_files.length} 个文件</summary>
                        {w.source_files.map((f, n) => (
                          <div key={n}>{f}</div>
                        ))}
                      </details>
                    )}
                  </article>
                ))}
              </section>
              {preview.length - omit.length > 2000 && (
                <small>每批最多 2,000 部，请筛选后点击「仅选当前结果」。</small>
              )}
              <Button
                disabled={
                  busy || omit.length === preview.length || preview.length - omit.length > 2000
                }
                onClick={() => run(submit)}
              >
                开始采集
              </Button>
            </>
          )}
        </>
      ) : current ? (
        <>
          <Group justify="space-between">
            <Button variant="subtle" onClick={() => setCurrent(undefined)}>
              返回列表
            </Button>
            <Badge>{states[current.status]}</Badge>
          </Group>
          <h2>{current.title || current.request.query}</h2>
          <small>
            原查询 · {current.request.query} {current.request.year}{" "}
            {current.request.targets?.length
              ? " · " + current.request.targets.length + " 个文件"
              : ""}
          </small>
          {current.output && (
            <small>
              服务端导出 ·{" "}
              {current.output === "pending"
                ? "等待生成"
                : current.output === "failed"
                  ? "自动导出失败，请手动下载"
                  : current.output}
            </small>
          )}
          {current.note && <small>{current.note}</small>}
          {record && (
            <>
              <SnapshotView record={record} />
              {exports}
              <Button
                variant="light"
                disabled={busy}
                onClick={() => run(() => exportIds([current.id]))}
              >
                下载此作品
              </Button>
              {(!!current.request.targets?.length || !!selection.length) && (
                <Checkbox
                  label="替换已有匹配和未锁定字段"
                  checked={replace}
                  onChange={(e) => setReplace(e.target.checked)}
                />
              )}
              {!!current.request.targets?.length && (
                <Button
                  disabled={busy}
                  onClick={() => run(() => change("apply", { id: current.id, replace }))}
                >
                  写入原选条目 ({current.request.targets.length})
                </Button>
              )}
              {!!selection.length && (
                <Button
                  disabled={busy}
                  variant="light"
                  onClick={() =>
                    run(() =>
                      change("apply", {
                        id: current.id,
                        replace,
                        targets: selection.map(({ id, revision }) => ({ id, revision })),
                      }),
                    )
                  }
                >
                  写入当前勾选的 {selection.length} 个文件
                </Button>
              )}
            </>
          )}
          {current.request.kind !== "av" && (
            <>
              <b>纠正匹配</b>
              <Group align="end">
                <TextInput
                  label="片名或来源编号"
                  value={term}
                  onChange={(e) => setTerm(e.target.value)}
                />
                <Button
                  disabled={busy || !term}
                  onClick={() =>
                    run(async () => {
                      const result = await call<SearchResult>(lib.id, "search", {
                        item: { kind: current.request.kind, query: term, languages },
                      });
                      setHits(result.candidates);
                      setNotice(
                        result.notes.join(" ") || (!result.candidates.length ? "未找到候选" : ""),
                      );
                    })
                  }
                >
                  搜索候选
                </Button>
              </Group>
              {hits.map((hit) => (
                <article key={hit.provider + hit.id}>
                  {hit.cover_url?.startsWith("https://") && (
                    <img
                      loading="lazy"
                      referrerPolicy="no-referrer"
                      height={80}
                      alt=""
                      src={hit.cover_url}
                    />
                  )}
                  <div>
                    {hit.title}
                    <small>
                      {hit.provider} · {hit.id} · {hit.year} {hit.original_languages.join(" / ")}
                    </small>
                  </div>
                  <Button
                    size="xs"
                    disabled={busy}
                    onClick={() => run(() => correction(hit.provider, hit.id))}
                  >
                    选用
                  </Button>
                </article>
              ))}
              {corrections}
            </>
          )}
        </>
      ) : (
        <>
          <Group grow>
            <TextInput
              placeholder="搜索历史"
              value={q}
              onChange={(e) => {
                setQ(e.target.value);
                setOffset(0);
              }}
            />
            <Select
              aria-label="任务状态"
              value={status}
              data={[
                { label: "全部状态", value: "" },
                ...Object.entries(states).map(([value, label]) => ({ value, label })),
              ]}
              onChange={(next) => {
                setStatus(next ?? "");
                setOffset(0);
              }}
            />
            <Select
              aria-label="作品类型"
              value={type}
              data={[
                { label: "全部类型", value: "" },
                ...Object.entries(kinds).map(([value, label]) => ({ value, label })),
              ]}
              onChange={(next) => {
                setType(next ?? "");
                setOffset(0);
              }}
            />
            <TextInput
              placeholder="原始语言，如 ja"
              value={language}
              onChange={(e) => {
                setLanguage(e.target.value);
                setOffset(0);
              }}
            />
          </Group>
          {batch && (
            <Group gap={4}>
              <Button size="xs" variant="subtle" onClick={() => history()}>
                全部批次
              </Button>
              <b>批次 {batch.slice(0, 8)}</b>
              {Object.entries(actions).map(([a, title]) => (
                <Button
                  key={a}
                  variant="light"
                  size="xs"
                  disabled={busy}
                  onClick={() => run(() => change(a, { batch }))}
                >
                  {title}整批
                </Button>
              ))}
            </Group>
          )}
          {jobs.isError && <p>读取任务失败</p>}
          {jobs.data && !rows.length && <p>暂无匹配记录</p>}
          {rows.length > 0 && (
            <Group>
              <Button
                variant="subtle"
                size="xs"
                onClick={() =>
                  setChecked(rows.filter((j) => ["review", "failed", "done"].includes(j.status)))
                }
              >
                选择本页
              </Button>
              <Button size="xs" variant="subtle" onClick={() => setChecked([])}>
                清空 ({checked.length})
              </Button>
            </Group>
          )}
          {!!checked.length && (
            <>
              <details>
                <summary>统一纠正所选作品</summary>
                {corrections}
              </details>
              {exports}
              {checked.every((j) => j.status === "done" && j.request.targets?.length) && (
                <Button
                  variant="light"
                  disabled={busy}
                  onClick={() => run(() => change("apply", { ids: checked.map((j) => j.id) }))}
                >
                  批量补齐原选条目
                </Button>
              )}
              <Button
                disabled={busy || checked.some((j) => j.status !== "done")}
                onClick={() => run(() => exportIds(checked.map((j) => j.id)))}
              >
                导出所选作品
              </Button>
            </>
          )}
          {rows.map((job) => (
            <article key={job.id}>
              <Checkbox
                aria-label={"选择 " + job.request.query}
                disabled={!["review", "failed", "done"].includes(job.status)}
                checked={checked.some((j) => j.id === job.id)}
                onChange={(e) =>
                  setChecked(
                    e.target.checked ? [...checked, job] : checked.filter((j) => j.id !== job.id),
                  )
                }
              />
              <div className="job">
                <b>{job.title || job.request.query}</b>
                <small>
                  {kinds[job.request.kind]} · {new Date(job.created).toLocaleString()}{" "}
                  {job.applied ? " · 已写入" : ""}
                </small>
                {job.output && (
                  <small>
                    {job.output === "pending"
                      ? "正在导出"
                      : job.output === "failed"
                        ? "导出失败"
                        : "已导出"}
                  </small>
                )}
                {job.note && <small>{job.note}</small>}
              </div>
              <Group gap={4}>
                <Badge variant="light">{states[job.status]}</Badge>
                {!batch && (
                  <Button variant="subtle" size="xs" onClick={() => history(job.batch)}>
                    查看批次
                  </Button>
                )}
                {["done", "failed", "review"].includes(job.status) && (
                  <Button
                    size="xs"
                    variant="light"
                    disabled={busy}
                    onClick={() => run(() => open(job))}
                  >
                    {job.status === "done" ? "查看结果" : "纠正匹配"}
                  </Button>
                )}
                {controls[job.status]?.map((a) => (
                  <Button
                    key={a}
                    variant="subtle"
                    size="xs"
                    disabled={busy}
                    onClick={() => run(() => change(a, { id: job.id }))}
                  >
                    {actions[a]}
                  </Button>
                ))}
              </Group>
            </article>
          ))}
          <Group justify="space-between">
            <Button disabled={offset === 0} onClick={() => setOffset(offset - 30)}>
              上一页
            </Button>
            共 {total} 条
            <Button disabled={offset + 30 >= total} onClick={() => setOffset(offset + 30)}>
              下一页
            </Button>
          </Group>
        </>
      )}
    </Stack>
  );
}
