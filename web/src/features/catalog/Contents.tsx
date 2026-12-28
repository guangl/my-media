import { useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { api } from "../../api/client";
import { Notice } from "../ui/Notice";
import { Pager } from "../ui/Pager";
import type { CatalogItem, Library } from "../../gen/mymedia/v1/system_pb";

export function Contents({ lib, item }: { lib: Library; item: CatalogItem }) {
  const [offset, setOffset] = useState(0);
  const page = useQuery({
    queryKey: ["contents", lib.id, item.id, item.revision, offset],
    queryFn: () => api.catalog({ libraryId: lib.id, contentsId: item.id, offset }),
  });
  if (page.isError) return <Notice kind="error">目录读取失败，请重新打开。</Notice>;
  if (!page.data) return <Notice>正在读取目录…</Notice>;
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
        <Pager
          label="目录分页"
          offset={offset}
          pageSize={100}
          total={total}
          hasNext={offset + contents.length < total}
          onChange={setOffset}
          previousLabel="上 100 项"
          nextLabel="下 100 项"
        />
      )}
    </section>
  );
}
