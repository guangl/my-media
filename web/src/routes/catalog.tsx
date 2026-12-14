import { createFileRoute, Link } from "@tanstack/react-router";
import { useQuery } from "@tanstack/react-query";
import { LayoutGrid, List, Search, SlidersHorizontal, RefreshCw } from "lucide-react";
import {
  Drawer,
  Button,
  Checkbox,
  Group,
  NativeSelect,
  Stack,
  Textarea,
  TextInput,
} from "@mantine/core";
import { ConnectError } from "@connectrpc/connect";
import { useState } from "react";
import { api } from "../api";
import { providers, fields, states } from "../catalog";
import type {
  Candidate,
  CatalogItem,
  ScanRulesRequest,
  ScanRulesResponse,
  Library,
} from "../gen/mymedia/v1/system_pb";
export const Route = createFileRoute("/catalog")({
  component: Catalog,
  validateSearch: (v: Record<string, unknown>): { library?: string } =>
    typeof v.library === "string" ? { library: v.library } : {},
});
function errorText(e: unknown) {
  return e instanceof ConnectError ? e.rawMessage : "请求失败，检查服务连接后重试。";
}
function Catalog() {
  const { library: lib } = Route.useSearch();
  const navigate = Route.useNavigate();
  const libs = useQuery({ queryKey: ["libraries"], queryFn: () => api.listLibraries({}) });
  const list = libs.data?.libraries ?? [];
  const selected = list.find((l) => l.id === lib) ?? list[0];
  return (
    <main className="catalog">
      <div className="heading">
        <h1>入库管理</h1>
        <Link to="/setup">管理媒体库</Link>
      </div>
      {selected ? (
        <>
          <NativeSelect
            className="libraryPicker"
            aria-label="当前媒体库"
            data={list.map((l) => ({ value: l.id, label: l.name + " · " + l.language }))}
            value={selected.id}
            onChange={(e) => void navigate({ search: { library: e.target.value } })}
          />
          <LibraryView key={selected.id} lib={selected} />
        </>
      ) : (
        <p>{libs.isError ? "无法读取媒体库" : libs.isPending ? "正在连接…" : "请先创建媒体库。"}</p>
      )}
    </main>
  );
}
function LibraryView({ lib }: { lib: Library }) {
  const [grid, setGrid] = useState(true);
  const [opened, open] = useState(false);
  const [search, setSearch] = useState("");
  const [query, setQuery] = useState("");
  const [filter, setFilter] = useState("");
  const [pages, setPages] = useState([""]);
  const [selection, setSelection] = useState<CatalogItem[]>([]);
  const [notice, setNotice] = useState("");
  const [busy, setBusy] = useState(false);
  const after = pages.at(-1) ?? "";
  const data = useQuery({
    queryKey: ["catalog", lib.id, after, filter, query],
    queryFn: () => api.catalog({ libraryId: lib.id, after, filter, query }),
    refetchInterval: 3000,
  });
  const rules = useQuery({
    queryKey: ["rules", lib.id],
    queryFn: () => api.scanRules({ libraryId: lib.id, action: "get" }),
  });
  const items = data.data?.items ?? [];
  function reset() {
    setPages([""]);
    setSelection([]);
    setNotice("");
  }
  async function act(
    action: string,
    extra: {
      scope?: string;
      provider?: string;
      externalId?: string;
      unlock?: string[];
      fields?: { key: string; value: string }[];
    } = {},
  ) {
    if (action === "confirm" && !confirm("确认从片库隐藏所选缺失记录？不会删除磁盘文件。")) return;
    setBusy(true);
    setNotice("");
    try {
      const result = await api.changeItems({
        libraryId: lib.id,
        action,
        ids: selection.map((i) => i.id),
        revisions: selection.map((i) => i.revision),
        ...extra,
      });
      setNotice("已更新 " + result.affected + " 条记录。");
      setSelection([]);
      open(false);
      await data.refetch();
    } catch (e) {
      setNotice(errorText(e));
    } finally {
      setBusy(false);
    }
  }
  const item = selection[0];
  return (
    <>
      {rules.data?.rules && (
        <Rules
          initial={rules.data.rules}
          refresh={() => {
            void rules.refetch();
            void data.refetch();
          }}
        />
      )}
      {rules.isError && <p className="warn">读取扫描规则失败</p>}
      <section className="results">
        <Group justify="space-between">
          <h2>库内文件 · {data.data?.total ?? 0}</h2>
          <Group gap={6}>
            <span>待采集 {data.data?.pending ?? 0}</span>
            <Button
              aria-label="网格显示"
              aria-pressed={grid}
              variant={grid ? "light" : "subtle"}
              onClick={() => setGrid(true)}
            >
              <LayoutGrid size={19} />
            </Button>
            <Button
              aria-label="列表显示"
              aria-pressed={!grid}
              variant={grid ? "subtle" : "light"}
              onClick={() => setGrid(false)}
            >
              <List size={19} />
            </Button>
          </Group>
        </Group>
        <form
          className="filters"
          onSubmit={(e) => {
            e.preventDefault();
            reset();
            setQuery(search.trim());
          }}
        >
          <div className="pair">
            <TextInput
              aria-label="查找"
              leftSection={<Search size={16} aria-hidden />}
              value={search}
              placeholder="名称、路径或来源 ID"
              onChange={(e) => setSearch(e.target.value)}
            />
            <NativeSelect
              aria-label="处理状态"
              value={filter}
              data={[
                { value: "", label: "全部" },
                ...Object.entries(states).map(([value, label]) => ({ value, label })),
              ]}
              onChange={(e) => {
                setFilter(e.target.value);
                reset();
              }}
            />
          </div>
          <Group gap={6}>
            <Button type="submit" variant="filled" color="cyan">
              查询
            </Button>
            <Button
              leftSection={<RefreshCw size={15} aria-hidden />}
              variant="default"
              disabled={busy}
              onClick={async () => {
                try {
                  await api.manageTask({ action: "scan", id: lib.id, priority: 1 });
                  setNotice("扫描已提交，可在任务页查看。");
                } catch (e) {
                  setNotice(errorText(e));
                }
              }}
            >
              重新扫描
            </Button>
            <Button variant="subtle" onClick={() => setSelection(selection.length ? [] : items)}>
              {selection.length ? "清空选择" : "选择本页"}
            </Button>
            {selection.length > 0 && (
              <Button onClick={() => open(true)}>编辑所选 ({selection.length})</Button>
            )}
          </Group>
        </form>
        {notice && (
          <p role="status" className="warn">
            {notice}
          </p>
        )}
        {item && (
          <Drawer
            size="lg"
            position="right"
            opened={opened}
            onClose={() => open(false)}
            title={selection.length > 1 ? "已选 " + selection.length + " 项" : item.title}
            closeButtonProps={{ "aria-label": "关闭" }}
          >
            <fieldset disabled={busy}>
              <div className="edit">
                {notice && (
                  <p className="warn" role="status">
                    {notice}
                  </p>
                )}
                {selection.length === 1 && (
                  <>
                    <img
                      className="still"
                      src={item.thumbnail || "/art/" + lib.kind + ".svg"}
                      alt=""
                    />
                    <p>{item.path}</p>
                    <p>
                      {item.technical} · {item.reason}
                    </p>
                  </>
                )}
                {selection.some(
                  (old) => !items.some((i) => i.id === old.id && i.revision === old.revision),
                ) && <p className="warn">记录已更新，请重新选择后再提交。</p>}
                <Group my="sm">
                  <Button variant="light" onClick={() => act("refresh")}>
                    重刮所选
                  </Button>
                  {selection.length === 1 && (
                    <>
                      <Button variant="light" onClick={() => act("refresh", { scope: "series" })}>
                        整部重刮
                      </Button>
                      {item.season && (
                        <Button variant="light" onClick={() => act("refresh", { scope: "season" })}>
                          本季重刮
                        </Button>
                      )}
                    </>
                  )}
                  <Button variant="light" onClick={() => act("recheck")}>
                    重新检测
                  </Button>
                  {selection.every((i) => i.state === "held") && (
                    <Button color="orange" onClick={() => act("confirm")}>
                      确认缺失
                    </Button>
                  )}
                </Group>
                <Editor
                  key={selection.map((s) => s.id).join(",")}
                  item={item}
                  single={selection.length === 1}
                  lib={lib}
                  act={act}
                />
              </div>
            </fieldset>
          </Drawer>
        )}
        {data.isError ? (
          <p className="warn">读取失败，请检查数据库连接。</p>
        ) : !items.length ? (
          <p>{data.isPending ? "正在读取…" : "没有符合条件的记录。"}</p>
        ) : (
          <div className={grid ? "mediaGrid" : "mediaList"}>
            {items.map((i) => (
              <div className="line media" key={i.id}>
                <Checkbox
                  aria-label={"选择 " + i.title}
                  checked={selection.some((s) => s.id === i.id)}
                  onChange={(e) =>
                    setSelection(
                      e.target.checked ? [...selection, i] : selection.filter((v) => v.id !== i.id),
                    )
                  }
                />
                <img
                  className="thumb"
                  alt=""
                  loading="lazy"
                  src={i.thumbnail || "/art/" + lib.kind + ".svg"}
                />
                <div style={{ flex: 1 }}>
                  <button
                    className="itemName"
                    onClick={() => {
                      setSelection([i]);
                      setNotice("");
                      open(true);
                    }}
                  >
                    {i.title} {i.season && "S" + i.season} {i.episode && "E" + i.episode}
                  </button>
                  <p title={i.path}>{i.path}</p>
                  <p>
                    {i.technical} {i.externalId && i.provider + " · " + i.externalId}
                  </p>
                  <span className={i.playable ? "ok" : "warn"}>
                    {states[i.state]} · {i.playable ? "通过快速检查" : "暂不可用"} {i.reason}
                  </span>
                </div>
              </div>
            ))}
          </div>
        )}
        <Group mt="md">
          <Button
            variant="light"
            disabled={pages.length === 1}
            onClick={() => {
              setSelection([]);
              setPages(pages.slice(0, -1));
            }}
          >
            上一页
          </Button>
          第 {pages.length} 页
          <Button
            variant="light"
            disabled={!data.data?.next}
            onClick={() => {
              setSelection([]);
              setPages([...pages, data.data!.next]);
            }}
          >
            下一页
          </Button>
        </Group>
      </section>
    </>
  );
}
type EditOptions = {
  provider?: string;
  externalId?: string;
  fields?: { key: string; value: string }[];
  unlock?: string[];
};
function Editor({
  item,
  single,
  lib,
  act,
}: {
  item: CatalogItem;
  single: boolean;
  lib: Library;
  act: (action: string, extra: EditOptions) => Promise<void>;
}) {
  const initial: Record<string, string> = {
    ...Object.fromEntries(item.fields.map((f) => [f.key, f.value])),
    series: item.series,
    season: item.season,
    episode: item.episode,
  };
  const [values, setValues] = useState(initial);
  const [unlock, setUnlock] = useState<string[]>([]);
  const [provider, setProvider] = useState(item.provider === "local" ? "tmdb" : item.provider);
  const [externalId, setId] = useState(single ? item.externalId : "");
  const [title, setTitle] = useState(item.series);
  const [year, setYear] = useState("");
  const [mediaType, setType] = useState(
    initial.mediaType ||
      (lib.kind === "movie" || (lib.kind === "documentary" && !item.season) ? "movie" : "tv"),
  );
  const [searching, setSearching] = useState(false);
  const [matches, setMatches] = useState<Candidate[]>([]);
  const [message, setMessage] = useState("");
  const changes = Object.keys(fields)
    .filter((k) => values[k] !== initial[k] && !unlock.includes(k))
    .map((key) => ({ key, value: values[key] }));
  async function search() {
    setSearching(true);
    setMessage("检索中…");
    setMatches([]);
    try {
      const reply = await api.candidates({ provider, title, year, mediaType, libraryId: lib.id });
      setMatches(reply.matches);
      setMessage(reply.matches.length ? "" : "未找到候选，可直接填写来源 ID。");
    } catch (e) {
      setMessage(errorText(e));
    } finally {
      setSearching(false);
    }
  }
  const match = (id: string) =>
    act("match", { provider, externalId: id, fields: [{ key: "mediaType", value: mediaType }] });
  return (
    <>
      <details>
        <summary>搜索候选与纠正匹配</summary>
        <fieldset disabled={searching}>
          <Stack mt="md">
            <div className="pair">
              <NativeSelect
                label="来源"
                data={providers.slice(1)}
                value={provider}
                onChange={(e) => {
                  setProvider(e.target.value);
                  setMatches([]);
                  setId("");
                }}
              />
              <NativeSelect
                label="类型"
                value={mediaType}
                data={[
                  { value: "movie", label: "电影" },
                  { value: "tv", label: "剧集" },
                ]}
                onChange={(e) => {
                  setType(e.target.value);
                  setMatches([]);
                }}
              />
              <TextInput
                label="中文名或原名"
                value={title}
                onChange={(e) => setTitle(e.target.value)}
              />
              <TextInput label="年份" value={year} onChange={(e) => setYear(e.target.value)} />
            </div>
            <Group>
              <Button variant="light" onClick={search}>
                搜索候选
              </Button>
              {message}
            </Group>
            {matches.map((c) => (
              <div className="line" key={c.externalId}>
                {c.poster.startsWith("https://") && (
                  <img
                    className="poster"
                    src={c.poster}
                    referrerPolicy="no-referrer"
                    alt="候选海报"
                  />
                )}
                <div>
                  <h2>
                    {c.title} {c.year}
                  </h2>
                  <p>
                    {c.original} · {c.externalId}
                  </p>
                  <p>{c.summary.slice(0, 180)}</p>
                  <Button color="cyan" onClick={() => match(c.externalId)}>
                    使用此匹配
                  </Button>
                </div>
              </div>
            ))}
            <TextInput
              label="直接指定来源 ID"
              value={externalId}
              onChange={(e) => setId(e.target.value)}
              description="所选文件将共用此来源。不同季可分别绑定 Bangumi 条目。"
            />
            <Button disabled={!externalId.trim()} onClick={() => match(externalId.trim())}>
              应用来源 ID
            </Button>
          </Stack>
        </fieldset>
      </details>
      {single && (
        <details>
          <summary>编辑资料与锁定字段</summary>
          <p>修改后自动锁定，重刮时保留。解除锁定后可再次从来源刷新。</p>
          <div className="pair">
            {Object.entries(fields).map(([k, label]) => (
              <div
                key={k}
                className={["summary", "episodeSummary", "series"].includes(k) ? "wide" : undefined}
              >
                <Textarea
                  autosize
                  label={label}
                  value={values[k] ?? ""}
                  disabled={unlock.includes(k)}
                  onChange={(e) => setValues({ ...values, [k]: e.target.value })}
                />
                {item.locked.includes(k) && (
                  <Checkbox
                    mt="xs"
                    label="解除锁定"
                    checked={unlock.includes(k)}
                    onChange={(e) =>
                      setUnlock(e.target.checked ? [...unlock, k] : unlock.filter((v) => v !== k))
                    }
                  />
                )}
              </div>
            ))}
          </div>
          <div className="save">
            <Button
              color="cyan"
              disabled={!changes.length && !unlock.length}
              onClick={() => act("edit", { fields: changes, unlock })}
            >
              保存修改
            </Button>
          </div>
        </details>
      )}
      {single && item.nextRefresh && (
        <p>下次刷新 · {new Date(item.nextRefresh).toLocaleString("zh-CN")}</p>
      )}
    </>
  );
}
function Rules({ initial, refresh }: { initial: ScanRulesRequest; refresh: () => void }) {
  const [r, set] = useState(initial);
  const [preview, setPreview] = useState<ScanRulesResponse>();
  const [busy, setBusy] = useState(false);
  const [msg, note] = useState("");
  async function submit(action: string, after = "") {
    setBusy(true);
    note("");
    try {
      const res = await api.scanRules({ ...r, action, after }, { timeoutMs: 120000 });
      if (action === "preview") setPreview(res);
      else {
        setPreview(undefined);
        refresh();
        note("已保存，系统将按新规则核对目录。");
      }
    } catch (e) {
      note(errorText(e));
    } finally {
      setBusy(false);
    }
  }
  return (
    <section className="panel">
      <details>
        <summary>
          <SlidersHorizontal size={18} aria-hidden />
          来源、实时监听与扫描规则
        </summary>
        <fieldset disabled={busy}>
          <Stack mt="lg">
            <div className="pair">
              <NativeSelect
                label="默认采集来源"
                value={r.provider}
                data={providers}
                onChange={(e) => set({ ...r, provider: e.target.value })}
              />
              <TextInput
                type="number"
                min={0}
                max={3650}
                label="资料刷新间隔（天，0 为自动）"
                value={r.refreshDays}
                onChange={(e) => set({ ...r, refreshDays: Number(e.target.value) })}
              />
            </div>
            <Checkbox
              label="监听目录变化"
              checked={r.watch}
              onChange={(e) => set({ ...r, watch: e.target.checked })}
            />
            <div className="pair">
              {(["folders", "extensions", "globs", "patterns"] as const).map((k, i) => (
                <Textarea
                  autosize
                  minRows={2}
                  key={k}
                  label={["排除目录", "排除扩展名", "通配符", "正则表达式"][i]}
                  description="每行一条"
                  value={r[k]}
                  onChange={(e) => set({ ...r, [k]: e.target.value })}
                />
              ))}
              <TextInput
                type="number"
                min={0}
                label="最小大小（KiB）"
                value={r.minKib}
                onChange={(e) => set({ ...r, minKib: Number(e.target.value) })}
              />
              <TextInput
                type="number"
                min={0}
                label="最小时长（秒）"
                value={r.minSeconds}
                onChange={(e) => set({ ...r, minSeconds: Number(e.target.value) })}
              />
            </div>
            <Group>
              <Button variant="light" onClick={() => submit("preview")}>
                预览规则
              </Button>
              <Button color="cyan" onClick={() => submit("save")}>
                保存并核对
              </Button>
            </Group>
            {msg && <p role="status">{msg}</p>}
            {preview && (
              <div>
                <h2>
                  纳入 {preview.included} · 排除 {preview.excluded}
                </h2>
                {preview.preview.map((i) => (
                  <p key={i.key}>
                    {i.value} · {i.key}
                  </p>
                ))}
                {preview.next && (
                  <Button onClick={() => submit("preview", preview.next)}>下一页</Button>
                )}
              </div>
            )}
          </Stack>
        </fieldset>
      </details>
    </section>
  );
}
