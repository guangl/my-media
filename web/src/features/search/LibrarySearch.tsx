import { Button, Group } from "@mantine/core";
import { useDebouncedValue } from "@mantine/hooks";
import { useInfiniteQuery, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { ChevronRight, Film, History, Search } from "lucide-react";
import { useState } from "react";
import { api } from "../../api/client";
import { localArtwork } from "../common/artwork";
import { info } from "../libraries/fields";
import { EmptyState } from "../ui/EmptyState";
import { FilterChips } from "../ui/FilterChips";
import { Notice } from "../ui/Notice";
import { SearchField } from "../ui/SearchField";
import { groups, remember, resultLabel, visibleResults } from "./model";
import type { Recent, SearchGroup } from "./model";
import "./search.css";

const recentKey = ["recentLibrarySearches"];

export function LibrarySearch() {
  const client = useQueryClient();
  const [recent, setRecent] = useState(() => client.getQueryData<Recent[]>(recentKey) ?? []);
  const [text, setText] = useState("");
  const [composing, setComposing] = useState(false);
  const [group, setGroup] = useState<SearchGroup>("work");
  const draft = text.trim();
  const [query, , { flush }] = useDebouncedValue(composing ? "" : draft, 300);
  function save(next: Recent[]) {
    // Keep only explicit searches in this tab's query cache, never in URLs or local storage.
    client.setQueryData(recentKey, next);
    setRecent(next);
  }
  function record() {
    if (draft) save(remember(recent, { query: draft, group }));
  }
  return (
    <main className="librarySearch">
      <div className="heading">
        <h1>跨库搜索</h1>
        <Link to="/catalog">返回入库</Link>
      </div>
      <section className="panel">
        <form
          role="search"
          onSubmit={(event) => {
            event.preventDefault();
            if (!composing) {
              flush();
              record();
            }
          }}
        >
          <SearchField
            aria-label="搜索本地媒体库"
            placeholder="片名、拼音、人物、角色或来源 ID"
            value={text}
            autoFocus
            autoComplete="off"
            onCompositionStart={() => setComposing(true)}
            onCompositionEnd={() => setComposing(false)}
            onChange={setText}
          />
          <Button type="submit" disabled={!draft}>
            搜索
          </Button>
        </form>
        <FilterChips label="搜索范围" options={groups} value={group} onChange={setGroup} />
      </section>
      {!draft ? (
        recent.length ? (
          <section className="panel">
            <Group justify="space-between" mb="sm">
              <h2>最近搜索</h2>
              <Button variant="subtle" onClick={() => save([])}>
                清空搜索记录
              </Button>
            </Group>
            <Group gap="xs">
              {recent.map((entry) => (
                <Button
                  key={entry.group + ":" + entry.query}
                  variant="default"
                  leftSection={<History size={16} aria-hidden />}
                  onClick={() => {
                    setText(entry.query);
                    setGroup(entry.group);
                  }}
                >
                  <span style={{ overflow: "hidden", textOverflow: "ellipsis" }}>
                    {groups.find(({ value }) => value === entry.group)?.label} · {entry.query}
                  </span>
                </Button>
              ))}
            </Group>
          </section>
        ) : (
          <EmptyState icon={Search}>
            搜索本地媒体库中的作品和文件。私密视频不在此处显示。
          </EmptyState>
        )
      ) : !composing && draft === query ? (
        <Results query={query} group={group} record={record} />
      ) : null}
    </main>
  );
}

function Results({ query, group, record }: Recent & { record: () => void }) {
  const libraries = useQuery({
    queryKey: ["libraries"],
    queryFn: ({ signal }) => api.listLibraries({}, { signal }),
  });
  const results = useInfiniteQuery({
    queryKey: ["librarySearch", query, group],
    initialPageParam: "",
    queryFn: ({ signal, pageParam }) =>
      api.catalog(
        { allLibraries: true, query, searchGroup: group, after: pageParam, displayOnly: true },
        { signal },
      ),
    getNextPageParam: (last, _, __, params) =>
      last.next && !params.includes(last.next) ? last.next : undefined,
    gcTime: 0,
    refetchOnWindowFocus: false,
  });
  if (!libraries.data || !results.data) {
    return libraries.isError || results.isError ? (
      <Notice
        kind="error"
        action={{
          label: "重试",
          onClick: () => {
            if (libraries.isError) void libraries.refetch();
            if (results.isError) void results.refetch();
          },
        }}
      >
        搜索失败，请检查服务连接。
      </Notice>
    ) : (
      <Notice>正在搜索本地媒体库…</Notice>
    );
  }
  const items = visibleResults(results.data.pages, libraries.data.libraries);
  return (
    <>
      {results.data.pages[0].literalSearch && <Notice>当前仅按原文匹配，拼音搜索暂不可用。</Notice>}
      {items.length ? (
        <>
          <p role="status">
            已显示 {items.length} 项{group === "work" && " · 每部作品列出一个匹配文件"}
          </p>
          <div className="libraryHits">
            {items.map((item) => {
              const { title, description, detail } = resultLabel(item);
              const image = localArtwork(item.thumbnail) || localArtwork(info(item, "poster"));
              return (
                <Link
                  key={item.id}
                  to="/catalog"
                  search={{ library: item.libraryId, files: "1", item: item.id }}
                  onClick={record}
                >
                  <span className="hitPoster">
                    <Film aria-hidden size={22} />
                    {image && (
                      <img
                        src={image}
                        alt=""
                        loading="lazy"
                        onError={(event) => {
                          event.currentTarget.hidden = true;
                        }}
                      />
                    )}
                  </span>
                  <span className="hitInfo">
                    <strong>{title}</strong>
                    <span>{description}</span>
                    {detail && detail !== title && <small>{detail}</small>}
                  </span>
                  <ChevronRight size={18} aria-hidden />
                </Link>
              );
            })}
          </div>
        </>
      ) : (
        <EmptyState>
          {results.hasNextPage ? "本页没有可显示的文件。" : "没有找到匹配的条目。"}
        </EmptyState>
      )}
      {results.hasNextPage && (
        <Group justify="center" mt="lg">
          <Button
            variant="default"
            loading={results.isFetching}
            onClick={() => void results.fetchNextPage()}
          >
            {results.isFetchNextPageError ? "加载失败，点击重试" : "加载更多结果"}
          </Button>
        </Group>
      )}
    </>
  );
}
