import { Link } from "@tanstack/react-router";
import { useQuery } from "@tanstack/react-query";
import { NativeSelect } from "@mantine/core";
import { api } from "../../api/client";
import { LibraryView } from "./LibraryView";

export function Catalog({
  lib,
  item,
  onLibraryChange,
}: {
  lib?: string;
  item?: string | undefined;
  onLibraryChange: (value: string) => void;
}) {
  const libs = useQuery({ queryKey: ["libraries"], queryFn: () => api.listLibraries({}) });
  const target = useQuery({
    queryKey: ["catalog-target", item],
    queryFn: () => api.catalog({ itemIds: item ? [item] : [], skipStats: true }),
    enabled: !!item,
    retry: false,
    refetchOnWindowFocus: false,
  });
  const initial = target.data?.items.find((row) => row.id === item && row.libraryId === lib);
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
            onChange={(e) => onLibraryChange(e.target.value)}
          />
          {item && target.isPending ? (
            <p>正在加载条目…</p>
          ) : (
            <>
              {item && !initial && <p>无法打开指定条目，请核对媒体库和文件状态。</p>}
              <LibraryView key={selected.id + (item ?? "")} lib={selected} initial={initial} />
            </>
          )}
        </>
      ) : (
        <p>{libs.isError ? "无法读取媒体库" : libs.isPending ? "正在连接…" : "请先创建媒体库。"}</p>
      )}
    </main>
  );
}
