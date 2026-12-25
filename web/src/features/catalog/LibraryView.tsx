import { postJson } from "../../api/management";
import { canRefresh, changeCatalogItems } from "./catalogChanges";
import type { ChangeOptions } from "./catalogChanges";
import { More } from "../common/More";
import { info, seasons } from "../libraries/fields";
import { Works, catalogWorkKey } from "./Works";
import { MovieSets } from "../collections/MovieSets";
import { FileActions } from "./FileActions";
import { Duplicates } from "./Duplicates";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Ellipsis, Search, RefreshCw } from "lucide-react";
import { Tooltip, Menu, Button, Group, Select, TextInput } from "@mantine/core";
import { CatalogRows, isPrivateMovie } from "./CatalogRows";
import { useEffect, useState } from "react";
import { api } from "../../api/client";
import { localOnly } from "../libraries/options";
import type { CatalogItem, Library } from "../../gen/mymedia/v1/system_pb";
import { errorText } from "./errorText";
import { Rules } from "./Rules";
import { useLibraryCatalog } from "./useLibraryCatalog";
import { useCatalogTable } from "./useCatalogTable";
import { useLibraryScan } from "./useLibraryScan";
import { CatalogDialog } from "./CatalogDialog";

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
  function locate(item?: CatalogItem) {
    if (item) client.setQueryData(["catalog-target", item.id], item);
    position(lib.id, work?.workKey, season, item?.id);
  }
  const [selection, setSelection] = useState<CatalogItem[]>(initial ? [initial] : []);
  const [notice, setNotice] = useState("");
  const [busy, setBusy] = useState(false);
  const client = useQueryClient();
  const { scanTip, rescan } = useLibraryScan(lib.id, setSelection, setNotice);
  const {
    items,
    view,
    grouped,
    first,
    data,
    options,
    captionChoices,
    caption,
    setCaption,
    missingOnly,
    setMissingOnly,
    setQuery,
    key,
    sort,
    setOrder,
  } = useLibraryCatalog(lib, work, season, files);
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
  const table = useCatalogTable(items, selection, setSelection, setNotice);
  function reset() {
    setSelection([]);
    setNotice("");
  }
  async function act(action: string, extra: ChangeOptions = {}) {
    setBusy(true);
    setNotice("");
    try {
      const reload = canRefresh(action);
      const targets = reload && single && item ? [item] : selection;
      const result = await changeCatalogItems(api, lib.id, action, targets, extra);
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
                      onClick={rescan}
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
          <CatalogDialog
            lib={lib}
            item={item}
            selection={selection}
            notice={notice}
            busy={busy}
            opened={opened}
            changed={!!changed}
            act={act}
            onEdit={(next) => setSelection([next])}
            onClose={() => {
              open(false);
              locate();
              setNotice("");
            }}
          />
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
                  void postJson("/manage/prioritize/" + lib.id, w.workKey).catch(() => {});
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
