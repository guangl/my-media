import { useLayoutEffect, useMemo, useRef, useState } from "react";
import type { LocalPlayerProps } from "../localMedia/player";
import { Pager } from "../ui/Pager";
import { SearchField } from "../ui/SearchField";
import { searchChapters } from "./reading";

const pageSize = 100;

export function ChapterDirectory({
  units,
  index,
  onIndexChange,
}: Pick<LocalPlayerProps, "units" | "index" | "onIndexChange">) {
  const [query, setQuery] = useState("");
  const [offset, setOffset] = useState(() => index - (index % pageSize));
  const matches = useMemo(() => searchChapters(units, query), [units, query]);
  const list = useRef<HTMLDivElement>(null);

  useLayoutEffect(() => {
    const target = list.current?.querySelector<HTMLElement>('[aria-current="location"]');
    if (list.current) {
      list.current.scrollTop =
        target && !query ? target.offsetTop - list.current.clientHeight / 3 : 0;
    }
  }, [offset, query]);

  return (
    <div className="novelDirectory">
      <SearchField
        maxLength={100}
        aria-label="搜索章节"
        placeholder="搜索章节、卷名或序号"
        value={query}
        onChange={(text) => {
          setQuery(text);
          setOffset(text ? 0 : index - (index % pageSize));
        }}
      />
      <div className="novelEntries" ref={list}>
        {!matches.length && <p role="status">没有找到匹配的章节</p>}
        {matches.slice(offset, offset + pageSize).map((i) => (
          <button
            key={i}
            type="button"
            aria-current={i === index ? "location" : undefined}
            onClick={() => onIndexChange(i)}
          >
            <span>{i + 1}</span>
            <span>
              {units[i].group && <small>{units[i].group}</small>}
              {units[i].title}
            </span>
          </button>
        ))}
      </div>
      {matches.length > pageSize && (
        <Pager
          label="章节目录分页"
          offset={offset}
          total={matches.length}
          pageSize={pageSize}
          onChange={setOffset}
        />
      )}
    </div>
  );
}
