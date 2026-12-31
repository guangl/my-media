import { Link } from "@tanstack/react-router";
import { useQuery } from "@tanstack/react-query";
import { Group, Select } from "@mantine/core";
import { api } from "../../api/client";
import { EpisodeReport } from "../episodes/EpisodeReport";
import { isEpisodic } from "../libraries/options";
import type { CatalogFilterValues } from "./views/filters";
import { Notice } from "../ui/Notice";
import { catalogWorkKey } from "./Works";
import type { CatalogPosition } from "./useCatalogSelection";
import { LibraryView } from "./LibraryView";

export function Catalog({
  work,
  season,
  position,
  files,
  lib,
  item,
  initialFilters,
  onLibraryChange,
}: {
  work: string | undefined;
  season: string;
  position: CatalogPosition;
  files: boolean;
  lib?: string;
  item?: string | undefined;
  initialFilters?: Partial<CatalogFilterValues>;
  onLibraryChange: (value: string) => void;
}) {
  const libs = useQuery({ queryKey: ["libraries"], queryFn: () => api.listLibraries({}) });
  const target = useQuery({
    queryKey: ["catalog-target", item],
    queryFn: async ({ signal }) =>
      (await api.catalog({ itemIds: item ? [item] : [], skipStats: true }, { signal })).items[0] ??
      null,
    refetchInterval: (q) =>
      ["queued", "running"].includes(q.state.data?.state ?? "") ? 1500 : 6000,
    enabled: !!item,
    retry: false,
    refetchOnWindowFocus: false,
  });
  const initial = target.data?.libraryId === lib ? (target.data ?? undefined) : undefined;
  const series = useQuery({
    queryKey: catalogWorkKey(lib, work),
    enabled: !!work && !!lib,
    queryFn: async ({ signal }) =>
      (
        await api.catalog(
          {
            libraryId: lib,
            searchGroup: "series",
            criteria: [{ key: "workKey", value: work ?? "" }],
          },
          { signal },
        )
      ).items[0] ?? null,
    staleTime: 30000,
  });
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
          <Group gap="sm" mb="md">
            <Select
              w="min(340px, 100%)"
              aria-label="当前媒体库"
              data={list.map((l) => ({ value: l.id, label: l.name + " · " + l.language }))}
              value={selected.id}
              onChange={(next) => onLibraryChange(next ?? "")}
            />
            {isEpisodic(selected.kind) && !work && (
              <>
                <EpisodeReport key={selected.id} library={selected} />
                <Link
                  to="/catalog"
                  search={{ library: selected.id, files: files ? undefined : "1" }}
                >
                  {files ? "按作品查看" : "按文件查看"}
                </Link>
              </>
            )}
          </Group>
          {(item && target.isPending) || (work && series.isPending) ? (
            <Notice>正在加载条目…</Notice>
          ) : (
            <>
              {item && !initial && <Notice kind="warning">当前条目已不可用。</Notice>}
              <LibraryView
                files={files}
                key={JSON.stringify([files, selected.id, initialFilters])}
                initialFilters={lib === selected.id ? initialFilters : undefined}
                work={series.data ?? undefined}
                season={season}
                position={position}
                lib={selected}
                initial={initial}
              />
            </>
          )}
        </>
      ) : libs.isError ? (
        <Notice kind="error">无法读取媒体库</Notice>
      ) : (
        <Notice>{libs.isPending ? "正在连接…" : "请先创建媒体库。"}</Notice>
      )}
    </main>
  );
}
