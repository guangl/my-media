import { useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { Button, Group } from "@mantine/core";
import { api } from "../../api/client";
import type { CatalogItem, Library } from "../../gen/mymedia/v1/system_pb";

export function Contents({ lib, item }: { lib: Library; item: CatalogItem }) {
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
