import { Harvest } from "../harvest/Harvest";
import { SubtitleJobs } from "../subtitles/SubtitleJobs";
import { Segments } from "../segments/Segments";
import { Versions } from "../versions/Versions";
import { MovieSets } from "../collections/MovieSets";
import { Duplicates } from "./Duplicates";
import { FileActions } from "./FileActions";
import { LibrarySettings } from "./LibrarySettings";
import { Inventory } from "../inventory/Inventory";
import { useQuery } from "@tanstack/react-query";
import { LayoutGrid, List, Search, RefreshCw } from "lucide-react";
import { Drawer, Button, Group, NativeSelect, TextInput } from "@mantine/core";
import { useTable, functionalUpdate, type SortingState } from "@tanstack/react-table";
import { CatalogRows, catalogFeatures } from "./CatalogRows";
import { useState } from "react";
import { api } from "../../api/client";
import { states, localOnly } from "./options";
import type { CatalogItem, Library } from "../../gen/mymedia/v1/system_pb";
import { errorText } from "./errorText";
import { Editor } from "./Editor";
import { Rules } from "./Rules";

const columns = [{ accessorKey: "path" }];
const emptyPage: CatalogItem[] = [];

export function LibraryView({ lib, initial }: { lib: Library; initial?: CatalogItem | undefined }) {
  const [grid, setGrid] = useState(true);
  const [opened, open] = useState(!!initial);
  const [search, setSearch] = useState("");
  const [query, setQuery] = useState("");
  const [caption, setCaption] = useState("");
  const [filter, setFilter] = useState("");
  const [pages, setPages] = useState([""]);
  const [selection, setSelection] = useState<CatalogItem[]>(initial ? [initial] : []);
  const [notice, setNotice] = useState("");
  const [busy, setBusy] = useState(false);
  const [sorting, setSorting] = useState<SortingState>([]);
  const sort = sorting.length ? (sorting[0].desc ? "path_desc" : "path_asc") : "";
  const after = pages.at(-1) ?? "";
  const data = useQuery({
    queryKey: ["catalog", lib.id, after, filter, query, sort, caption],
    queryFn: ({ signal }) =>
      api.catalog(
        {
          libraryId: lib.id,
          after,
          filter,
          query,
          sort,
          criteria: caption ? [{ key: "chinese", value: caption }] : [],
        },
        { signal },
      ),
    gcTime: 30000,
    refetchInterval: 3000,
  });
  const rules = useQuery({
    queryKey: ["rules", lib.id],
    queryFn: () => api.scanRules({ libraryId: lib.id, action: "get" }),
  });
  const items = data.data?.items ?? emptyPage;
  const rowSelection = Object.fromEntries(selection.map((item) => [item.id, true] as const));
  const table = useTable({
    features: catalogFeatures,
    data: items,
    columns,
    getRowId: (item) => item.id,
    manualPagination: true,
    manualSorting: true,
    state: { sorting, rowSelection },
    onSortingChange: (next) => {
      setSorting(next);
      setPages([""]);
      setNotice("");
    },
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
  const local = localOnly(lib.kind);
  const item = selection[0];
  return (
    <>
      {rules.data?.rules && (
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
          <h2>库内文件 · {data.data?.total ?? 0}</h2>
          <Group gap={6}>
            {!local && (
              <FileActions
                lib={lib}
                selection={selection}
                done={() => {
                  reset();
                  void data.refetch();
                }}
              />
            )}
            {lib.kind === "movie" && <MovieSets library={lib.id} selection={selection} />}
            {!local && (
              <Duplicates
                key={lib.id}
                lib={lib}
                done={() => {
                  reset();
                  void data.refetch();
                }}
              />
            )}
            {!local && (
              <Harvest
                lib={lib}
                selection={selection}
                done={() => {
                  reset();
                  void data.refetch();
                }}
              />
            )}
            {!local && <SubtitleJobs library={lib.id} selection={selection} />}
            {["anime", "series", "documentary"].includes(lib.kind) && <Inventory lib={lib} />}
            {!local && (
              <LibrarySettings lib={lib} item={selection.length === 1 ? item : undefined} />
            )}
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
              placeholder="名称、拼音、首字母、路径或来源 ID"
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
          {!local && (
            <NativeSelect
              aria-label="中文字幕"
              value={caption}
              data={[
                { value: "", label: "全部字幕状态" },
                { value: "track", label: "可切换中文" },
                { value: "hard", label: "仅中文硬字幕" },
                { value: "no", label: "确认缺中文" },
                { value: "unknown", label: "中文字幕待核实" },
              ]}
              onChange={(e) => {
                setCaption(e.target.value);
                reset();
              }}
            />
          )}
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
            <NativeSelect
              aria-label="排序方式"
              value={sort}
              data={[
                { value: "", label: "默认排序" },
                { value: "path_asc", label: "路径升序" },
                { value: "path_desc", label: "路径降序" },
              ]}
              onChange={(e) => {
                const value = e.currentTarget.value;
                table.setSorting(value ? [{ id: "path", desc: value === "path_desc" }] : []);
              }}
            />
            <Button
              variant="subtle"
              disabled={!items.length}
              onClick={() => table.toggleAllPageRowsSelected()}
            >
              {table.getIsAllPageRowsSelected() ? "取消本页" : "选择本页"}
            </Button>
            {selection.length > 0 && (
              <Button variant="subtle" onClick={() => table.resetRowSelection(true)}>
                清空选择
              </Button>
            )}
            {item &&
              selection.length === 1 &&
              ["anime", "series", "documentary"].includes(lib.kind) && (
                <Segments key={item.id} id={item.id} />
              )}
            {!local && selection.length > 0 && (
              <Versions
                library={lib.id}
                selection={selection}
                done={() => {
                  reset();
                  void data.refetch();
                }}
              />
            )}
            {selection.length > 0 && (
              <Button onClick={() => open(true)}>编辑所选 ({selection.length})</Button>
            )}
          </Group>
        </form>
        {data.data?.literalSearch && (
          <p role="status">当前仅按原文匹配。可缩小搜索范围，或稍后再试拼音搜索。</p>
        )}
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
                      {item.technical} {item.reason}
                    </p>
                    {local && item.state === "indexed" && (
                      <Contents key={item.id + item.revision} lib={lib} item={item} />
                    )}
                  </>
                )}
                {selection.some((old) =>
                  items.some((i) => i.id === old.id && i.revision !== old.revision),
                ) && <p className="warn">记录已更新，请重新选择后再提交。</p>}
                <Group my="sm">
                  {!local && (
                    <>
                      {" "}
                      <Button variant="light" onClick={() => act("refresh")}>
                        重刮所选
                      </Button>
                      {selection.length === 1 && (
                        <>
                          <Button
                            variant="light"
                            onClick={() => act("refresh", { scope: "series" })}
                          >
                            整部重刮
                          </Button>
                          {item.season && (
                            <Button
                              variant="light"
                              onClick={() => act("refresh", { scope: "season" })}
                            >
                              本季重刮
                            </Button>
                          )}
                        </>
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
          <CatalogRows
            key={JSON.stringify([sort, after, filter, query, caption])}
            grid={grid}
            rows={table.getRowModel().rows}
            kind={lib.kind}
            edit={(i) => {
              setSelection([i]);
              setNotice("");
              open(true);
            }}
          />
        )}
        <Group mt="md">
          <Button
            variant="light"
            disabled={pages.length === 1}
            onClick={() => {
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
