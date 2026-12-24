import { localArtwork } from "./artwork";
import { Works, More, info, seasons, catalogWorkKey } from "./Works";
import { CaptionEvidence } from "../subtitles/SubtitleJobs";
import { MovieSets } from "../collections/MovieSets";
import { FileActions } from "./FileActions";
import { Duplicates } from "./Duplicates";

import { useQuery, useInfiniteQuery, useQueryClient } from "@tanstack/react-query";
import { ChevronDown, Ellipsis, Search, RefreshCw } from "lucide-react";
import {
  CopyButton,
  Tooltip,
  Menu,
  Modal,
  Tabs,
  Button,
  Group,
  Select,
  TextInput,
} from "@mantine/core";
import { useTable, functionalUpdate } from "@tanstack/react-table";
import {
  CatalogRows,
  catalogFeatures,
  catalogImage,
  isPrivateMovie,
  usesMoviePoster,
} from "./CatalogRows";
import { useEffect, useState, useMemo } from "react";
import { api } from "../../api/client";
import { localOnly } from "./options";
import type { CatalogItem, Library } from "../../gen/mymedia/v1/system_pb";
import { errorText } from "./errorText";
import { Editor } from "./Editor";
import { Rules } from "./Rules";

const columns = [{ accessorKey: "path" }];
const emptyPage: CatalogItem[] = [];

export function LibraryView({
  work,
  season,
  position,
  files,
  lib,
  initial,
}: {
  work: CatalogItem | undefined;
  season: string;
  position: (library: string, work?: string, season?: string, item?: string) => void;
  files: boolean;
  lib: Library;
  initial?: CatalogItem | undefined;
}) {
  const [opened, open] = useState(!!initial);
  const [search, setSearch] = useState("");
  const [query, setQuery] = useState("");
  const [caption, setCaption] = useState("");
  const [missingOnly, setMissingOnly] = useState(false);
  const episodic = ["anime", "series", "documentary"].includes(lib.kind);
  const view = episodic && !files ? "works" : "files";
  function locate(item?: CatalogItem) {
    if (item) client.setQueryData(["catalog-target", item.id], item);
    position(lib.id, work?.workKey, season, item?.id);
  }
  const grouped = view === "works" && !work;
  const [selection, setSelection] = useState<CatalogItem[]>(initial ? [initial] : []);
  const [notice, setNotice] = useState("");
  const [busy, setBusy] = useState(false);
  const client = useQueryClient();
  const [scanId, setScanId] = useState("");
  const [scanTip, setScanTip] = useState(false);
  useEffect(() => {
    if (!scanTip) return;
    const timer = window.setTimeout(() => setScanTip(false), 3000);
    return () => window.clearTimeout(timer);
  }, [scanTip, scanId]);
  const scan = useQuery({
    queryKey: ["catalogScan", lib.id, scanId],
    enabled: !!scanId,
    refetchInterval: 2000,
    queryFn: async ({ signal }) =>
      (await api.listTasks({ id: scanId }, { signal })).tasks[0] ?? null,
  });
  useEffect(() => {
    if (
      !scanId ||
      scan.data === undefined ||
      (scan.data && ["running", "queued", "paused"].includes(scan.data.status))
    )
      return;
    setScanId("");
    void client.invalidateQueries({ queryKey: ["catalog", lib.id] });
    void client.invalidateQueries({ queryKey: ["catalogFilters", lib.id] });
    if (scan.data?.status === "completed") {
      setSelection([]);
    } else if (scan.data?.reason) {
      setScanTip(false);
      setNotice(scan.data.reason);
    }
  }, [scan.data, scanId, lib.id, client]);
  const [order, setOrder] = useState("");
  const sort = order || (work ? "episode_asc" : "pinyin_asc");
  const key = [lib.id, view, work?.workKey, season, grouped && missingOnly, query, sort, caption];
  const data = useInfiniteQuery({
    queryKey: ["catalog", ...key],
    initialPageParam: "",
    queryFn: ({ signal, pageParam }) =>
      api.catalog(
        {
          libraryId: lib.id,
          after: pageParam,
          skipStats: !!work,
          query,
          searchGroup: grouped ? "series" : "",
          sort: grouped ? "" : sort,
          criteria: [
            ...(grouped && missingOnly ? [{ key: "gaps", value: "yes" }] : []),
            ...(caption ? [{ key: "chinese", value: caption }] : []),
            ...(work ? [{ key: "workKey", value: work.workKey }] : []),
            ...(work && season ? [{ key: "season", value: season }] : []),
          ],
        },
        { signal },
      ),
    getNextPageParam: (last, _, __, params) =>
      last.next && !params.includes(last.next) ? last.next : undefined,
    gcTime: 30000,
    refetchInterval: (q) =>
      q.state.data?.pages.length === 1 ? (grouped && missingOnly ? 60000 : 5000) : false,
  });
  const scope = new URLSearchParams({
    query,
    work: work?.workKey ?? "",
    season: work ? season : "",
  });
  const options = useQuery<{ state: string; caption: string }[]>({
    queryKey: ["catalogFilters", lib.id, scope.toString()],
    refetchInterval: 15000,
    queryFn: async ({ signal }) => {
      const response = await fetch("/manage/catalog-filters/" + lib.id + "?" + scope, { signal });
      if (!response.ok) throw new Error();
      return response.json();
    },
  });
  const available = options.data;
  const captionChoices = [
    { value: "track", label: "可切换中文" },
    { value: "hard", label: "仅中文硬字幕" },
    { value: "no", label: "缺中文字幕" },
    { value: "unknown", label: "尚未检出中文" },
  ].filter(
    ({ value }) =>
      value === caption ||
      options.isError ||
      available?.some((pair) => pair.caption === (value === "no" ? "missing" : value)),
  );
  const first = data.data?.pages[0];
  const more = data.hasNextPage ? (
    <More
      load={() => {
        if (!data.isFetching) void data.fetchNextPage();
      }}
      busy={data.isFetching}
      failed={data.isFetchNextPageError}
    />
  ) : null;
  const rules = useQuery({
    queryKey: ["rules", lib.id],
    queryFn: () => api.scanRules({ libraryId: lib.id, action: "get" }),
  });
  const items = useMemo(
    () =>
      data.data
        ? Array.from(
            new Map(
              data.data.pages.flatMap((p) => p.items).map((i) => [grouped ? i.workKey : i.id, i]),
            ).values(),
          )
        : emptyPage,
    [data.data, grouped],
  );
  const rowSelection = Object.fromEntries(selection.map((item) => [item.id, true] as const));
  const table = useTable({
    features: catalogFeatures,
    data: items,
    columns,
    getRowId: (item) => item.id,
    manualPagination: true,
    state: { rowSelection },
    onRowSelectionChange: (update) => {
      const next = functionalUpdate(update, rowSelection);
      // Preserve the revision seen when each item was selected, even across refetches.
      const result = selection
        .filter((item) => next[item.id])
        .concat(items.filter((item) => next[item.id] && !rowSelection[item.id]));
      if (result.length > 100) {
        setNotice("一次最多选择 100 项，请先取消部分选择。");
        return;
      }
      setSelection(result);
      setNotice("");
    },
  });
  function reset() {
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
    setBusy(true);
    setNotice("");
    try {
      const submit = (rows: CatalogItem[]) =>
        api.changeItems({
          libraryId: lib.id,
          action,
          ids: rows.map((i) => i.id),
          revisions: rows.map((i) => i.revision),
          ...extra,
        });
      const reload = action === "refresh" || action === "recheck";
      const targets = reload && single && item ? [item] : selection;
      const result = await submit(targets).catch(async (e) => {
        // Only replay a rejected refresh, never an edit or an ambiguous network failure.
        if (!reload || !errorText(e).includes("整批未提交")) throw e;
        const latest = new Map<string, CatalogItem>();
        for (let n = 0; n < targets.length; n += 50) {
          const page = await api.catalog({
            itemIds: targets.slice(n, n + 50).map((t) => t.id),
            skipStats: true,
          });
          for (const t of page.items) latest.set(t.id, t);
        }
        const rows = targets.map((t) => {
          const fresh = latest.get(t.id);
          if (
            !fresh ||
            fresh.libraryId !== lib.id ||
            fresh.path !== t.path ||
            fresh.workKey !== t.workKey ||
            fresh.season !== t.season
          )
            throw e;
          return fresh;
        });
        if (rows.every((t, n) => t.revision === targets[n].revision)) throw e;
        return submit(rows);
      });
      if (single && opened && item && (reload || action === "match")) {
        setNotice("");
        await client.invalidateQueries({ queryKey: ["catalog-target", item.id] });
        void data.refetch();
        return;
      }
      setNotice(
        action === "recheck"
          ? "已安排重新读取文件信息。"
          : action === "refresh"
            ? "已安排刷新 " + result.affected + " 项资料。"
            : "已更新 " + result.affected + " 条记录。",
      );
      setSelection([]);
      open(false);
      locate();
      await Promise.all([data.refetch(), options.refetch()]);
    } catch (e) {
      setNotice(errorText(e));
    } finally {
      setBusy(false);
    }
  }
  const local = localOnly(lib.kind);
  const item = opened && initial && initial.id === selection[0]?.id ? initial : selection[0];
  const changed =
    initial && initial.id === selection[0]?.id && initial.revision !== selection[0].revision;
  useEffect(() => {
    if (changed) void client.invalidateQueries({ queryKey: ["catalog", lib.id] });
  }, [changed, initial?.revision, client, lib.id]);
  const single = selection.length === 1;
  const standalone = single && item && (!item.episode || isPrivateMovie(item));
  const duration = Number(item?.technical.match(/([0-9.]+) 秒/)?.[1]);
  return (
    <>
      {view === "files" && rules.data?.rules && (
        <Rules
          kind={lib.kind}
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
          {work ? (
            <Group>
              <Button
                variant="subtle"
                onClick={() => {
                  position(lib.id);
                  setOrder("");

                  reset();
                }}
              >
                返回作品
              </Button>
              <h2>{work.title}</h2>
              {seasons(work).length > 1 && (
                <Select
                  aria-label="选择季"
                  value={season}
                  data={[
                    { value: "", label: "全部季" },
                    ...seasons(work).map((value) => ({
                      value,
                      label: value === "0" ? "特别篇" : "第 " + value + " 季",
                    })),
                  ]}
                  onChange={(v) => {
                    position(lib.id, work.workKey, v ?? "");
                    reset();
                  }}
                />
              )}
            </Group>
          ) : (
            <h2>
              {grouped ? "库内作品" : "库内文件"} · {first?.total ?? 0}
            </h2>
          )}
          <Group gap={6}>
            {lib.kind === "movie" && <MovieSets library={lib.id} selection={selection} />}
            {!local && !grouped && (
              <FileActions
                key={"files-" + lib.id}
                lib={lib}
                selection={selection}
                done={() => {
                  reset();
                  void data.refetch();
                }}
              />
            )}
            {!local && !grouped && !work && selection.length >= 2 && (
              <Duplicates
                key={lib.id}
                lib={lib}
                done={() => {
                  reset();
                  void data.refetch();
                }}
              />
            )}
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
              placeholder="名称、拼音、首字母、路径或来源 ID"
              onChange={(e) => setSearch(e.target.value)}
            />
            {grouped && (
              <Select
                aria-label="作品范围"
                value={missingOnly ? "gaps" : "all"}
                data={[
                  { value: "all", label: "全部作品" },
                  { value: "gaps", label: "缺集" },
                ]}
                onChange={(next) => {
                  setMissingOnly(next === "gaps");
                  reset();
                }}
              />
            )}
          </div>
          {!local &&
            (captionChoices.length > 1 ? (
              <Select
                aria-label="中文字幕"
                value={caption}
                data={[{ value: "", label: "全部字幕状态" }, ...captionChoices]}
                onChange={(next) => {
                  setCaption(next ?? "");
                  reset();
                }}
              />
            ) : (
              caption && (
                <Button
                  variant="subtle"
                  onClick={() => {
                    setCaption("");
                    reset();
                  }}
                >
                  清除筛选 · {captionChoices[0]?.label}
                </Button>
              )
            ))}
          <Group gap={6}>
            <Button type="submit" variant="filled" color="cyan">
              查询
            </Button>
            {!grouped && (
              <Select
                aria-label="排序方式"
                allowDeselect={false}
                value={sort}
                data={[
                  ...(work ? [{ value: "episode_asc", label: "集数顺序" }] : []),
                  { value: "pinyin_asc", label: "名称 · 升序" },
                  { value: "pinyin_desc", label: "名称 · 降序" },
                  { value: "added_desc", label: "入库时间 · 最新" },
                  { value: "added_asc", label: "入库时间 · 最早" },
                  { value: "filmed_desc", label: "拍摄时间 · 最新" },
                  { value: "filmed_asc", label: "拍摄时间 · 最早" },
                ]}
                onChange={(next) => {
                  setOrder(next ?? "");
                  setNotice("");
                }}
              />
            )}
            <Tooltip
              opened={scanTip}
              label={<span role="status">扫描已提交，可在任务页查看。</span>}
              withArrow
            >
              <span>
                <Menu position="bottom-end">
                  <Menu.Target>
                    <Button variant="default" aria-label="更多操作">
                      <Ellipsis size={18} />
                    </Button>
                  </Menu.Target>
                  <Menu.Dropdown>
                    <Menu.Item
                      leftSection={<RefreshCw size={15} />}
                      disabled={busy}
                      onClick={async () => {
                        try {
                          const task = await api.manageTask({
                            action: "scan",
                            id: lib.id,
                          });
                          setScanId(task.id);
                          setNotice("");
                          setScanTip(true);
                        } catch (e) {
                          setScanTip(false);
                          setNotice(errorText(e));
                        }
                      }}
                    >
                      重新扫描
                    </Menu.Item>
                    {!grouped && (
                      <Menu.Item
                        disabled={!items.length}
                        onClick={() => table.toggleAllPageRowsSelected()}
                      >
                        {table.getIsAllPageRowsSelected() ? "取消全选" : "选择已加载"}
                      </Menu.Item>
                    )}
                  </Menu.Dropdown>
                </Menu>
              </span>
            </Tooltip>
          </Group>
        </form>
        {!grouped && sort.startsWith("filmed_") && <p>没有拍摄日期时按发行日期或年份排序。</p>}
        {!grouped && selection.length > 0 && (
          <div className="batchActions">
            {selection.length > 0 && (
              <Button variant="subtle" onClick={() => table.resetRowSelection(true)}>
                清空选择
              </Button>
            )}
            {selection.length > 1 && (
              <>
                <strong>已选 {selection.length} 项</strong>
                {!local && (
                  <Button disabled={busy} onClick={() => act("refresh")}>
                    刷新所选资料
                  </Button>
                )}
                <Button disabled={busy} variant="default" onClick={() => act("recheck")}>
                  重新读取文件信息
                </Button>
                {!local && !selection.some(isPrivateMovie) && (
                  <Button disabled={busy} variant="subtle" onClick={() => open(true)}>
                    批量匹配
                  </Button>
                )}
              </>
            )}
          </div>
        )}
        {first?.literalSearch && (
          <p role="status">当前仅按原文匹配。可缩小搜索范围，或稍后再试拼音搜索。</p>
        )}
        {!opened && notice && (
          <p role="status" className="warn">
            {notice}
          </p>
        )}
        {item && (
          <Modal
            centered
            size="min(1160px, 92vw)"
            closeOnEscape={false}
            closeOnClickOutside
            radius="lg"
            padding="xl"
            classNames={{ content: "mediaDialog" }}
            overlayProps={{ backgroundOpacity: 0.45, blur: 4 }}
            opened={opened}
            onClose={() => {
              open(false);
              locate();
              setNotice("");
            }}
            title={
              selection.length > 1 ? (
                "批量匹配 · 已选 " + selection.length + " 项"
              ) : standalone ? (
                <span className="episodeHeading" data-autofocus tabIndex={-1}>
                  <small>{lib.name}</small>
                  <span>
                    {isPrivateMovie(item)
                      ? item.externalId || item.path.split("/").pop()
                      : item.title}
                  </span>
                </span>
              ) : item.episode ? (
                <span className="episodeHeading" data-autofocus tabIndex={-1}>
                  <small>{item.series || item.title}</small>
                  <span>
                    S{(item.season || "1").padStart(2, "0")} E{item.episode.padStart(2, "0")}
                    {" · "}
                    {info(item, "episodeTitle") || "第 " + item.episode + " 集"}
                  </span>
                </span>
              ) : (
                item.title
              )
            }
            closeButtonProps={{ "aria-label": "关闭" }}
          >
            <fieldset disabled={busy}>
              <div className="edit">
                {notice && (
                  <p className="warn" role="status">
                    {notice}
                  </p>
                )}
                {single && ["queued", "running"].includes(item.state) && (
                  <p role="status">正在更新资料…</p>
                )}
                {single && item.reason.includes("采集失败") && (
                  <p role="status" className="warn">
                    {item.reason}
                  </p>
                )}
                <Tabs
                  key={JSON.stringify(selection.map((s) => s.id))}
                  onChange={(tab) => {
                    if (tab === "edit" && single && changed) setSelection([item]);
                  }}
                  defaultValue={single ? "overview" : "match"}
                >
                  {single && (
                    <Tabs.List aria-label="媒体详情">
                      <Tabs.Tab value="overview">概览</Tabs.Tab>
                      {!local && !isPrivateMovie(item) && <Tabs.Tab value="match">匹配</Tabs.Tab>}
                      {single && <Tabs.Tab value="edit">资料</Tabs.Tab>}
                      {single && <Tabs.Tab value="file">文件</Tabs.Tab>}
                    </Tabs.List>
                  )}
                  {single && (
                    <Tabs.Panel value="overview" className="mediaOverview">
                      {single && (
                        <div className="mediaSummary">
                          <div
                            className="mediaHero"
                            data-poster={usesMoviePoster(item, lib.kind) || undefined}
                          >
                            <img
                              className="still"
                              data-jacket={isPrivateMovie(item) || undefined}
                              {...catalogImage(item, lib.kind)}
                              alt=""
                            />
                            <div>
                              <h3>
                                {standalone && isPrivateMovie(item) ? item.title : "媒体信息"}
                              </h3>
                              <dl className="mediaFacts">
                                {[
                                  [
                                    standalone ? "上映日期" : "播出日期",
                                    info(item, standalone ? "date" : "episodeAirDate"),
                                  ],
                                  ["时长", duration ? Math.round(duration / 60) + " 分钟" : ""],
                                  [
                                    "画质",
                                    item.technical
                                      .match(/2160p|1080p|720p|4k|\bsd\b/i)?.[0]
                                      ?.toUpperCase(),
                                  ],
                                  [
                                    "中文字幕",
                                    (
                                      {
                                        track: "可切换",
                                        hard: "内嵌画面",
                                        missing: "缺失",
                                      } as Record<string, string>
                                    )[item.chineseSubtitles],
                                  ],
                                  ["类型", info(item, "genres")],
                                  ["演员", info(item, "actors")],
                                  ["制作公司", info(item, "companies")],
                                ].map(
                                  ([label, value]) =>
                                    value && (
                                      <div key={label}>
                                        <dt>{label}</dt>
                                        <dd>{value}</dd>
                                      </div>
                                    ),
                                )}
                              </dl>
                              {!local && ["unknown", "hard"].includes(item.chineseSubtitles) && (
                                <CaptionEvidence library={lib.id} item={item} />
                              )}
                              {item.reason &&
                                ["held", "error", "missing", "offline"].includes(item.state) && (
                                  <p className="warn">{item.reason}</p>
                                )}
                            </div>
                          </div>
                          {info(item, standalone ? "summary" : "episodeSummary") && (
                            <div className="mediaSynopsis">
                              <h3>简介</h3>
                              <p>{info(item, standalone ? "summary" : "episodeSummary")}</p>
                            </div>
                          )}
                          {!local && !isPrivateMovie(item) && (
                            <Group gap="sm" align="flex-start">
                              {(
                                [
                                  ["poster", "作品海报"],
                                  ["seasonPoster", "季海报"],
                                  ["backdrop", "背景图"],
                                  ["landscape", "横版封面"],
                                  ["still", "剧照"],
                                ] as const
                              ).map(([key, label]) => {
                                const src = localArtwork(info(item, key));
                                if (
                                  !src ||
                                  (key === "still" && item.episode) ||
                                  (key === "seasonPoster" &&
                                    src === localArtwork(info(item, "poster")))
                                )
                                  return null;
                                return (
                                  <a key={key} href={src} target="_blank" rel="noreferrer">
                                    <img
                                      loading="lazy"
                                      src={src}
                                      alt={label}
                                      style={{
                                        display: "block",
                                        height: 100,
                                        maxWidth: 180,
                                        objectFit: "contain",
                                        borderRadius: 6,
                                      }}
                                      onError={(e) => {
                                        e.currentTarget.hidden = true;
                                      }}
                                    />
                                    <small>{label}</small>
                                  </a>
                                );
                              })}
                            </Group>
                          )}
                          {local && item.state === "indexed" && (
                            <Contents key={item.id + item.revision} lib={lib} item={item} />
                          )}
                        </div>
                      )}
                      <Group className="mediaActions" gap="xs">
                        {!local && (
                          <>
                            <Button onClick={() => act("refresh")}>
                              {standalone ? "刷新影片资料" : "刷新本集资料"}
                            </Button>
                            {single && !standalone && item.series && item.season && (
                              <Menu position="bottom-start">
                                <Menu.Target>
                                  <Button
                                    variant="default"
                                    rightSection={<ChevronDown size={15} />}
                                  >
                                    批量刷新资料
                                  </Button>
                                </Menu.Target>
                                <Menu.Dropdown>
                                  {item.season && (
                                    <Menu.Item onClick={() => act("refresh", { scope: "season" })}>
                                      刷新本季资料
                                    </Menu.Item>
                                  )}
                                  <Menu.Item onClick={() => act("refresh", { scope: "series" })}>
                                    刷新全部季资料
                                  </Menu.Item>
                                </Menu.Dropdown>
                              </Menu>
                            )}
                          </>
                        )}
                        <Button variant="light" onClick={() => act("recheck")}>
                          重新读取文件信息
                        </Button>
                      </Group>
                    </Tabs.Panel>
                  )}
                  {single && (
                    <Tabs.Panel value="file">
                      <Group justify="space-between">
                        <strong>{item.path.split("/").pop()}</strong>
                        <CopyButton value={item.path}>
                          {({ copied, copy }) => (
                            <Button size="xs" variant="subtle" onClick={copy}>
                              {copied ? "已复制" : "复制路径"}
                            </Button>
                          )}
                        </CopyButton>
                      </Group>
                      <p className="filePath">{item.path}</p>
                      <dl className="fileFacts">
                        {item.technical
                          .split(" · ")
                          .filter(Boolean)
                          .map((part, index) => (
                            <div key={index}>
                              <dt>
                                {part.endsWith("秒")
                                  ? "时长"
                                  : /^(\d+p|4k|sd)$/i.test(part)
                                    ? "分辨率"
                                    : part.includes(" / ")
                                      ? "视频 / 音频编码"
                                      : index === 0
                                        ? "封装格式"
                                        : "媒体参数"}
                              </dt>
                              <dd>
                                {part.endsWith("秒") && duration
                                  ? [
                                      Math.floor(duration / 3600),
                                      Math.floor(duration / 60) % 60,
                                      Math.floor(duration) % 60,
                                    ]
                                      .map((v) => String(v).padStart(2, "0"))
                                      .join(":")
                                  : index === 0 && part.includes(",") && item.path.includes(".")
                                    ? item.path.split(".").pop()?.toUpperCase()
                                    : part}
                              </dd>
                            </div>
                          ))}
                        {item.nextRefresh && (
                          <div>
                            <dt>下次资料刷新</dt>
                            <dd>{new Date(item.nextRefresh).toLocaleString("zh-CN")}</dd>
                          </div>
                        )}
                      </dl>
                    </Tabs.Panel>
                  )}
                  <Editor
                    key={selection[0].revision}
                    item={selection[0]}
                    single={selection.length === 1}
                    lib={lib}
                    act={act}
                  />
                </Tabs>
              </div>
            </fieldset>
          </Modal>
        )}
        {data.isError && !items.length ? (
          <p className="warn">读取失败，请检查数据库连接。</p>
        ) : !items.length ? (
          data.isPending ? (
            <div
              role="status"
              className={grouped || lib.kind === "movie" ? "loadTiles workGrid" : "loadTiles"}
              aria-label="正在读取"
            >
              {[1, 2, 3, 4].map((k) => (
                <i key={k} />
              ))}
            </div>
          ) : (
            <p>没有符合条件的记录。</p>
          )
        ) : grouped ? (
          <>
            <Works
              items={items}

              enter={(w) => {
                reset();
                client.setQueryData(catalogWorkKey(lib.id, w.workKey), w);
                position(lib.id, w.workKey);
                setOrder("");
                if (Number(info(w, "pending")) > 0)
                  void fetch("/manage/prioritize/" + lib.id, {
                    method: "POST",
                    headers: { "Content-Type": "application/json" },
                    body: JSON.stringify(w.workKey),
                  }).catch(() => {});
                window.scrollTo(0, 0);
              }}
            />
            {more}
          </>
        ) : (
          <CatalogRows
            more={more}
            key={JSON.stringify(key)}

            rows={table.getRowModel().rows}
            kind={lib.kind}
            edit={(i) => {
              locate(i);
              setSelection([i]);
              setNotice("");
              open(true);
            }}
          />
        )}
      </section>
    </>
  );
}

function Contents({ lib, item }: { lib: Library; item: CatalogItem }) {
  const [offset, setOffset] = useState(0);
  const page = useQuery({
    queryKey: ["contents", lib.id, item.id, item.revision, offset],
    queryFn: () => api.catalog({ libraryId: lib.id, contentsId: item.id, offset }),
  });
  if (page.isError) return <p className="warn">目录读取失败，请重新打开。</p>;
  if (!page.data) return <p>正在读取目录…</p>;
  const { contents, total } = page.data;
  return (
    <section>
      <h3>
        {{ music: "曲目", comic: "页面", novel: "章节" }[lib.kind]} · {total}
      </h3>
      <ol
        start={offset + 1}
        style={{ maxHeight: 300, overflow: "auto", overflowWrap: "anywhere" }}
        key={offset}
      >
        {contents.map((unit, i) => (
          <li key={offset + i}>
            {unit.group && unit.group + " · "}
            {unit.title}
            {lib.kind === "music" && " · " + (Number(unit.startMs) / 1000).toFixed(2) + " 秒"}
            {unit.line > 0 && " · 第 " + unit.line + " 行"}
          </li>
        ))}
      </ol>
      {total > 100 && (
        <Group>
          <Button disabled={!offset} onClick={() => setOffset(offset - 100)}>
            上 100 项
          </Button>
          <Button
            disabled={offset + contents.length >= total}
            onClick={() => setOffset(offset + 100)}
          >
            下 100 项
          </Button>
        </Group>
      )}
    </section>
  );
}
