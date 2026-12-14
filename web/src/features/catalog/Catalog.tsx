import { Link } from "@tanstack/react-router";
import { useQuery } from "@tanstack/react-query";
import { NativeSelect } from "@mantine/core";
import { api } from "../../api/client";
import { LibraryView } from "./LibraryView";

export function Catalog({
  lib,
  onLibraryChange,
}: {
  lib?: string;
  onLibraryChange: (value: string) => void;
}) {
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
            onChange={(e) => onLibraryChange(e.target.value)}
          />
          <LibraryView key={selected.id} lib={selected} />
        </>
      ) : (
        <p>{libs.isError ? "无法读取媒体库" : libs.isPending ? "正在连接…" : "请先创建媒体库。"}</p>
      )}
    </main>
  );
}
