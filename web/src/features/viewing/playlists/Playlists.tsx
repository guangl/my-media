import { create } from "@bufbuild/protobuf";
import { Button, Group, Stack, UnstyledButton } from "@mantine/core";
import { useQuery } from "@tanstack/react-query";
import { ListVideo, Pin, Plus, RefreshCw } from "lucide-react";
import { useState } from "react";
import { PlaylistSchema } from "../../../gen/mymedia/v1/system_pb";
import type { Playlist } from "../../../gen/mymedia/v1/system_pb";
import { EmptyState } from "../../ui/EmptyState";
import { Notice } from "../../ui/Notice";
import { Pager } from "../../ui/Pager";
import { Panel } from "../../ui/Panel";
import { SearchField } from "../../ui/SearchField";
import { newId } from "../../common/id";
import { shelfOptions, useVideos } from "../shared/shelf";
import { VideoArtwork } from "../shared/VideoArtwork";
import { pageOffset } from "./model";
import { PlaylistEditor } from "./PlaylistEditor";
import "./playlists.css";

const pageSize = 12;

export function Playlists() {
  const shelf = useQuery(shelfOptions);
  const [editing, setEditing] = useState<Playlist>();
  const [notice, setNotice] = useState("");
  const [filter, setFilter] = useState("");
  const [start, setStart] = useState(0);
  const keyword = filter.trim().toLowerCase();
  const all = shelf.data?.playlists ?? [];
  const matches = keyword
    ? all.filter(
        (p) => p.title.toLowerCase().includes(keyword) || p.summary.toLowerCase().includes(keyword),
      )
    : all;
  const offset = pageOffset(start, matches.length, pageSize);
  const page = matches.slice(offset, offset + pageSize);
  const covers = useVideos(page.flatMap((list) => list.coverId || list.items[0] || []));

  function edit(list: Playlist) {
    setNotice("");
    setEditing(list);
  }

  return (
    <Panel
      icon={ListVideo}
      title="我的片单"
      actions={
        <Group gap="xs">
          <Button
            variant="default"
            leftSection={<RefreshCw size={16} aria-hidden />}
            loading={shelf.isFetching}
            onClick={() => {
              setNotice("");
              void shelf.refetch();
              if (page.length && covers.isEnabled) void covers.refetch();
            }}
          >
            刷新
          </Button>
          <Button
            leftSection={<Plus size={17} aria-hidden />}
            onClick={() => edit(create(PlaylistSchema, { id: newId() }))}
          >
            新建片单
          </Button>
        </Group>
      }
    >
      <Stack>
        {notice && <Notice kind="success">{notice}</Notice>}
        {shelf.isError && <Notice kind="error">无法读取最新片单，请刷新重试。</Notice>}
        {shelf.isPending && <Notice>正在读取片单…</Notice>}
        {shelf.data && (
          <>
            {(all.length > 0 || filter) && (
              <SearchField
                aria-label="搜索片单"
                placeholder="搜索片单名称或简介"
                value={filter}
                onChange={(value) => {
                  setFilter(value);
                  setStart(0);
                }}
              />
            )}
            {matches.length === 0 ? (
              <EmptyState icon={ListVideo}>
                {keyword ? "没有匹配的片单" : "还没有片单。新建片单，按喜欢的顺序添加视频。"}
              </EmptyState>
            ) : (
              <div className="playlistGrid">
                {page.map((list) => {
                  const cover = covers.data?.get(list.coverId || list.items[0]);
                  return (
                    <UnstyledButton
                      key={list.id}
                      className="playlistCard"
                      aria-label={"编辑片单 " + list.title}
                      onClick={() => edit(list)}
                    >
                      {cover ? (
                        <VideoArtwork item={cover} className="playlistCover" />
                      ) : (
                        <span className="playlistCover">
                          <ListVideo size={24} aria-hidden />
                        </span>
                      )}
                      <span>
                        <strong>{list.title}</strong>
                        {list.summary && <span className="playlistSummary">{list.summary}</span>}
                        <small>
                          {list.pinned && (
                            <>
                              <Pin size={14} aria-hidden />
                              置顶 ·{" "}
                            </>
                          )}
                          {list.items.length} 个视频
                        </small>
                      </span>
                    </UnstyledButton>
                  );
                })}
              </div>
            )}
            {matches.length > pageSize && (
              <Pager
                label="片单分页"
                offset={offset}
                pageSize={pageSize}
                total={matches.length}
                onChange={setStart}
              />
            )}
          </>
        )}
      </Stack>
      {editing && (
        <PlaylistEditor
          original={editing}
          onClose={(feedback) => {
            setEditing(undefined);
            if (feedback) setNotice(feedback);
          }}
        />
      )}
    </Panel>
  );
}
