import { Button, Group, Modal, Stack } from "@mantine/core";
import { useInfiniteQuery } from "@tanstack/react-query";
import { Bookmark, BookmarkPlus, RefreshCw } from "lucide-react";
import { useState } from "react";
import { api } from "../../../api/client";
import { EmptyState } from "../../ui/EmptyState";
import { FilterChips } from "../../ui/FilterChips";
import { Notice } from "../../ui/Notice";
import { Panel } from "../../ui/Panel";
import { SearchField } from "../../ui/SearchField";
import { VideoPicker } from "../shared/VideoPicker";
import { newId } from "../../common/id";
import { videoTitle } from "../shared/format";
import { BookmarkDialog, bookmarkKey } from "./BookmarkDialog";
import { filterMarks, markTime, newMark } from "./model";
import type { Kind, Mark } from "./model";
import "./bookmarks.css";

const kinds = [
  { value: "all", label: "全部" },
  { value: "point", label: "时间点" },
  { value: "clip", label: "片段" },
] as const;

export function Bookmarks() {
  const [kind, setKind] = useState<Kind>("all");
  const [search, setSearch] = useState("");
  const [picking, setPicking] = useState(false);
  const [dialog, setDialog] = useState<{ mark: Mark; deleting?: boolean }>();
  const [feedback, setFeedback] = useState("");
  const query = useInfiniteQuery({
    networkMode: "always",
    queryKey: bookmarkKey,
    initialPageParam: "",
    queryFn: ({ signal, pageParam }) =>
      api.watchState({ action: "bookmarks", after: pageParam }, { signal, timeoutMs: 15000 }),
    getNextPageParam: (last, _, __, params) =>
      last.next && !params.includes(last.next) ? last.next : undefined,
  });
  const marks = query.data?.pages.flatMap((page) => page.bookmarks) ?? [];
  const matches = filterMarks(marks, kind, search);

  return (
    <Panel
      title="书签与片段"
      icon={Bookmark}
      actions={
        <Group gap="xs">
          <Button
            variant="default"
            leftSection={<RefreshCw size={16} aria-hidden />}
            loading={query.isFetching && !query.isFetchingNextPage}
            onClick={() => {
              setFeedback("");
              void query.refetch();
            }}
          >
            刷新
          </Button>
          <Button
            leftSection={<BookmarkPlus size={16} aria-hidden />}
            onClick={() => setPicking(true)}
          >
            添加书签
          </Button>
        </Group>
      }
    >
      <Stack gap="sm">
        {feedback && <Notice kind="success">{feedback}</Notice>}
        {query.isError && !query.isFetchNextPageError && (
          <Notice
            kind="error"
            action={{
              label: "重新读取",
              onClick: () => void query.refetch(),
              disabled: query.isFetching,
            }}
          >
            书签读取失败，请重试。
          </Notice>
        )}
        {query.isPending ? (
          <Notice>正在读取书签…</Notice>
        ) : marks.length ? (
          <>
            <div className="bookmarkFilters">
              <SearchField
                aria-label="搜索书签"
                placeholder="搜索片名、书签名称或备注"
                value={search}
                onChange={setSearch}
              />
              <FilterChips label="书签类型" options={kinds} value={kind} onChange={setKind} />
            </div>
            <p role="status">
              {query.hasNextPage
                ? "仅筛选已加载的 " + marks.length + " 条"
                : "共 " + marks.length + " 条"}
              {kind !== "all" || search.trim() ? " · 匹配 " + matches.length + " 条" : ""}
            </p>
            {matches.length ? (
              <div>
                {matches.map((mark) => (
                  <article key={mark.id} className="bookmarkRow">
                    <span>{markTime(mark)}</span>
                    <div>
                      <h3>{mark.name || mark.title || "未命名视频"}</h3>
                      {mark.name && <p>{mark.title || "未命名视频"}</p>}
                      {mark.note && <p className="bookmarkNote">{mark.note}</p>}
                    </div>
                    <Group gap={0}>
                      <Button variant="subtle" onClick={() => setDialog({ mark })}>
                        编辑
                      </Button>
                      <Button
                        variant="subtle"
                        color="red"
                        onClick={() => setDialog({ mark, deleting: true })}
                      >
                        删除
                      </Button>
                    </Group>
                  </article>
                ))}
              </div>
            ) : (
              <EmptyState icon={Bookmark}>已加载的书签中没有匹配项</EmptyState>
            )}
            {query.hasNextPage && (
              <Button
                variant="default"
                loading={query.isFetchingNextPage}
                disabled={query.isFetching}
                onClick={() => void query.fetchNextPage()}
              >
                {query.isFetchNextPageError ? "加载失败，点击重试" : "加载更多书签"}
              </Button>
            )}
          </>
        ) : (
          query.isSuccess && (
            <EmptyState icon={Bookmark}>
              还没有书签。可在这里选择视频，也可从观看记录标记时间点。
            </EmptyState>
          )
        )}
      </Stack>
      <Modal
        closeButtonProps={{ "aria-label": "关闭" }}
        opened={picking}
        onClose={() => setPicking(false)}
        title="选择视频"
        size="lg"
        centered
      >
        {picking && (
          <VideoPicker
            onPick={(item) => {
              setPicking(false);
              setDialog({ mark: newMark(newId(), item.id, videoTitle(item)) });
            }}
          />
        )}
      </Modal>
      {dialog && (
        <BookmarkDialog
          {...dialog}
          onClose={(saved) => {
            setFeedback(saved ? (dialog.deleting ? "已删除书签" : "已保存书签") : "");
            setDialog(undefined);
          }}
        />
      )}
    </Panel>
  );
}
