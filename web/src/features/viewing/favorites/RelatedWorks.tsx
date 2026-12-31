import { Button, Stack } from "@mantine/core";
import { useInfiniteQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { useMemo } from "react";
import { api } from "../../../api/client";
import type { CatalogItem, Favorite } from "../../../gen/mymedia/v1/system_pb";
import { EmptyState } from "../../ui/EmptyState";
import { Notice } from "../../ui/Notice";
import { videoTitle } from "../shared/format";
import { VideoArtwork } from "../shared/VideoArtwork";
import { creditSource, favoriteKey, relatedWorks } from "./model";

export function WorkLink({ item }: { item: CatalogItem }) {
  return (
    <Link to="/catalog" search={{ library: item.libraryId, files: "1", item: item.id }}>
      {item.series || videoTitle(item)}
    </Link>
  );
}

export function RelatedWorks({ favorite }: { favorite: Favorite }) {
  const query = useInfiniteQuery({
    networkMode: "always",
    queryKey: ["viewing", "credits", favoriteKey(favorite), favorite.name],
    initialPageParam: "",
    queryFn: ({ signal, pageParam }) =>
      api.catalog(
        {
          allLibraries: true,
          searchGroup: favorite.kind,
          query: favorite.name,
          after: pageParam,
          skipStats: true,
        },
        { signal, timeoutMs: 15000 },
      ),
    getNextPageParam: (last, _, __, seen) =>
      last.next && !seen.includes(last.next) ? last.next : undefined,
    gcTime: 0,
  });
  const items = useMemo(
    () => relatedWorks(favorite, query.data?.pages.flatMap((page) => page.items) ?? []),
    [favorite, query.data],
  );
  return (
    <Stack gap="sm">
      <p>
        {favorite.name} · {creditSource(favorite) || "按名称匹配，可能包含同名者"}
      </p>
      {query.isPending ? (
        <Notice>正在查找关联作品…</Notice>
      ) : (
        items.map((item) => (
          <div key={item.id} className="viewFavoriteItem">
            <VideoArtwork item={item} className="viewFavoriteImage" />
            <div>
              <WorkLink item={item} />
              <p>{item.libraryName}</p>
            </div>
          </div>
        ))
      )}
      {query.isError ? (
        <Notice
          kind="error"
          action={{
            label: "重试",
            onClick: () =>
              void (query.isFetchNextPageError ? query.fetchNextPage() : query.refetch()),
          }}
        >
          无法加载关联作品
        </Notice>
      ) : query.hasNextPage ? (
        <Button
          variant="default"
          loading={query.isFetching}
          onClick={() => void query.fetchNextPage()}
        >
          继续查找关联作品
        </Button>
      ) : query.isSuccess && !items.length ? (
        <EmptyState>本地媒体库暂无匹配作品</EmptyState>
      ) : null}
    </Stack>
  );
}
