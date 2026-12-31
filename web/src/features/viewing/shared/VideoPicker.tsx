import { Button, Stack, UnstyledButton } from "@mantine/core";
import { useDebouncedValue } from "@mantine/hooks";
import { useInfiniteQuery } from "@tanstack/react-query";
import { Check, Plus } from "lucide-react";
import { useState } from "react";
import { api } from "../../../api/client";
import type { CatalogItem } from "../../../gen/mymedia/v1/system_pb";
import { localOnly } from "../../libraries/options";
import { Notice } from "../../ui/Notice";
import { SearchField } from "../../ui/SearchField";
import { videoTitle } from "./format";
import { VideoArtwork } from "./VideoArtwork";
import "./picker.css";

type Props = {
  onPick: (item: CatalogItem) => void;
  exclude?: ReadonlySet<string>;
  worksOnly?: boolean;
};

export function VideoPicker({ onPick, exclude, worksOnly = false }: Props) {
  const [input, setInput] = useState("");
  const [query] = useDebouncedValue(input.trim(), 250);
  const waiting = query !== input.trim();
  const search = useInfiniteQuery({
    networkMode: "always",
    queryKey: ["viewing", "videos", "search", query, worksOnly],
    enabled: !!query && !waiting,
    gcTime: 0,
    initialPageParam: "",
    queryFn: ({ signal, pageParam }) =>
      api.catalog(
        {
          query,
          allLibraries: true,
          skipStats: true,
          displayOnly: true,
          after: pageParam,
          searchGroup: worksOnly ? "work" : "",
          criteria: worksOnly ? [{ key: "favorite", value: "no" }] : [],
        },
        { signal, timeoutMs: 15000 },
      ),
    getNextPageParam: ({ next }, _, __, cursors) =>
      next && !cursors.includes(next) ? next : undefined,
  });
  const items = new Map<string, CatalogItem>();
  for (const page of search.data?.pages ?? []) {
    for (const item of page.items) {
      if (!localOnly(item.libraryKind)) items.set(item.id, item);
    }
  }
  return (
    <Stack gap="xs">
      <SearchField
        label="搜索本地视频"
        placeholder={worksOnly ? "输入片名，查找未收藏的作品" : "输入片名、季集或文件名"}
        value={input}
        onChange={setInput}
        autoComplete="off"
      />
      {input.trim() &&
        (waiting || search.isPending ? (
          <p role="status">正在搜索…</p>
        ) : (
          <>
            {search.isError && (
              <Notice
                kind="error"
                action={{
                  label: "重试",
                  onClick: () =>
                    void (search.isFetchNextPageError ? search.fetchNextPage() : search.refetch()),
                  disabled: search.isFetching,
                }}
              >
                搜索失败，请重试。
              </Notice>
            )}
            {search.data?.pages[0].literalSearch && <p>当前仅按原文匹配。</p>}
            {items.size ? (
              <div className="viewingResults">
                {Array.from(items.values(), (item) => {
                  const selected = exclude?.has(item.id) || (worksOnly && item.favorite);
                  const title = videoTitle(item);
                  return (
                    <UnstyledButton
                      key={item.id}
                      type="button"
                      aria-label={(selected ? "已选择 " : "选择 ") + title}
                      disabled={selected}
                      onClick={() => onPick(item)}
                    >
                      <VideoArtwork item={item} />
                      <span>
                        <strong>{title}</strong>
                        <small>{[item.libraryName, item.path].filter(Boolean).join(" · ")}</small>
                      </span>
                      {selected ? <Check aria-hidden size={18} /> : <Plus aria-hidden size={18} />}
                    </UnstyledButton>
                  );
                })}
              </div>
            ) : (
              !search.isError && (
                <p role="status">
                  {search.hasNextPage ? "当前结果中暂无视频" : "没有匹配的本地视频"}
                </p>
              )
            )}
            {search.hasNextPage && !search.isFetchNextPageError && (
              <Button
                type="button"
                variant="subtle"
                loading={search.isFetching}
                onClick={() => void search.fetchNextPage()}
              >
                加载更多视频
              </Button>
            )}
          </>
        ))}
    </Stack>
  );
}
