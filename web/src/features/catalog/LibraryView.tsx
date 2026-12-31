import { EmptyState } from "../ui/EmptyState";
import { postJson } from "../../api/management";
import type { Filters } from "./savedFilters/model";
import { Inventory } from "./inventory/Inventory";
import { CatalogFilters } from "./CatalogFilters";
import { useCatalogSelection } from "./useCatalogSelection";
import type { CatalogPosition } from "./useCatalogSelection";
import { More } from "../common/More";
import { ActionNotice, Notice } from "../ui/Notice";
import { info, seasons } from "../libraries/fields";
import { Works, catalogWorkKey } from "./Works";
import { useMemo } from "react";
import { movieWall } from "../collections/model";
import { CollectionCards } from "../collections/CollectionCards";
import { MovieSets, useMovieSets } from "../collections/MovieSets";
import { FileActions } from "./FileActions";
import { Duplicates } from "./Duplicates";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Button, Group, Select } from "@mantine/core";
import { CatalogRows } from "./CatalogRows";
import { api } from "../../api/client";
import { localOnly } from "../libraries/options";
import { privateLibrary } from "../libraries/privacy";
import type { CatalogItem, Library } from "../../gen/mymedia/v1/system_pb";
import { Rules } from "./Rules";
import { useLibraryCatalog } from "./useLibraryCatalog";
import { useCatalogTable } from "./useCatalogTable";
import { useLibraryScan } from "./useLibraryScan";
import { PlaySelection } from "./LocalViewer";
import { CatalogDialog } from "./CatalogDialog";

export function LibraryView({
  work,
  season,
  position,
  files,
  lib,
  initial,
  initialFilters,
}: {
  work: CatalogItem | undefined;
  season: string;
  position: CatalogPosition;
  files: boolean;
  lib: Library;
  initial?: CatalogItem | undefined;
  initialFilters?: Partial<Filters>;
}) {
  const client = useQueryClient();
  const catalog = useLibraryCatalog(lib, work, season, files, initialFilters);
  const { items, view, grouped, first, data, key, setOrder } = catalog;
  const {
    opened,
    open,
    locate,
    selection,
    setSelection,
    notice,
    setNotice,
    busy,
    reset,
    act,
    item,
    changed,
  } = useCatalogSelection(lib.id, initial, catalog, (id) =>
    position(lib.id, work?.workKey, season, id),
  );
  const { scanTip, rescan } = useLibraryScan(lib.id, setSelection, setNotice);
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
  const sets = useMovieSets(lib.id, lib.kind === "movie");

  const canMerge =
    lib.kind === "movie" &&
    !catalog.query &&
    !catalog.caption &&
    !catalog.active.length &&
    !!sets.query.data?.groups.some((g) => !g.hidden && !g.id.startsWith("av:"));
  const merged = !!(canMerge && (sets.mergeOverride ?? sets.query.data?.collapsed));
  const wall = useMemo(
    () => movieWall(items, sets.query.data, merged),
    [items, sets.query.data, merged],
  );
  const table = useCatalogTable(wall.items, selection, setSelection, setNotice);
  const local = localOnly(lib.kind);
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
      {rules.isError && <Notice kind="error">读取扫描规则失败</Notice>}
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
              {merged
                ? "电影 · " + (first?.total ?? 0) + " 个文件"
                : (grouped ? "库内作品" : "库内文件") + " · " + (first?.total ?? 0)}
            </h2>
          )}
          <Group gap={6}>
            {!local && (
              <Inventory
                key={JSON.stringify(key)}
                library={lib}
                blocked={privateLibrary(lib) || first?.provider === "av"}
                selection={selection}
                query={catalog.query}
                criteria={catalog.criteria}
                literalSearch={first?.literalSearch}
                context={[
                  work?.title,
                  work && season && (season === "0" ? "特别篇" : "第 " + season + " 季"),
                  grouped && catalog.missingOnly && "缺集作品",
                  ...catalog.active.map(({ label }) => label),
                  catalog.captionChoices.find((item) => item.value === catalog.caption)?.label,
                  catalog.query && "“" + catalog.query + "”",
                ]
                  .filter(Boolean)
                  .join(" · ")}
              />
            )}
            {canMerge && (
              <Button
                variant="subtle"
                onClick={() => {
                  reset();
                  sets.setMerge(!merged);
                }}
              >
                {merged ? "显示单片" : "合并显示系列"}
              </Button>
            )}
            {lib.kind === "movie" && <MovieSets sets={sets} selection={selection} />}
            {!grouped && (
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
        <CatalogFilters
          lib={lib}
          selection={selection}
          catalog={catalog}
          table={table}
          local={local}
          scanTip={scanTip}
          busy={busy}
          rescan={rescan}
          reset={reset}
          clearNotice={() => setNotice(undefined)}
        />
        {!grouped && selection.length > 0 && (
          <div className="batchActions">
            <Button variant="subtle" onClick={() => table.resetRowSelection(true)}>
              清空选择
            </Button>
            {lib.kind === "music" && <PlaySelection lib={lib} selection={selection} />}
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
                {!local && (
                  <Button disabled={busy} variant="subtle" onClick={() => open(true)}>
                    批量匹配
                  </Button>
                )}
              </>
            )}
          </div>
        )}
        {first?.literalSearch && (
          <Notice>当前仅按原文匹配。可缩小搜索范围，或稍后再试拼音搜索。</Notice>
        )}
        {!opened && <ActionNotice result={notice} />}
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
              setNotice(undefined);
            }}
          />
        )}
        {data.isError && !items.length ? (
          <Notice kind="error">读取失败，请检查数据库连接。</Notice>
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
            <EmptyState>没有符合条件的记录。</EmptyState>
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
            cards={<CollectionCards groups={wall.groups} open={sets.setTarget} />}
            key={JSON.stringify(key)}
            rows={table.getRowModel().rows}
            kind={lib.kind}
            edit={(i) => {
              locate(i);
              setSelection([i]);
              setNotice(undefined);
              open(true);
            }}
          />
        )}
      </section>
    </>
  );
}
