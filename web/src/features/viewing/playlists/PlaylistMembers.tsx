import { ActionIcon, Button, Group, Menu } from "@mantine/core";
import { ArrowDown, ArrowUp, Ellipsis, Image, X } from "lucide-react";
import { useState } from "react";
import type { Playlist } from "../../../gen/mymedia/v1/system_pb";
import { Notice } from "../../ui/Notice";
import { Pager } from "../../ui/Pager";
import { videoTitle } from "../shared/format";
import { useVideos } from "../shared/shelf";
import { VideoArtwork } from "../shared/VideoArtwork";
import { VideoPicker } from "../shared/VideoPicker";
import { appendVideo, maxItems, moveVideo, pageOffset, removeVideo } from "./model";

const pageSize = 10;
type Props = { draft: Playlist; change: (next: Playlist) => void };

export function PlaylistMembers({ draft, change }: Props) {
  const [start, setStart] = useState(0);
  const total = draft.items.length;
  const offset = pageOffset(start, total, pageSize);
  const page = draft.items.slice(offset, offset + pageSize);
  const videos = useVideos(page);

  function move(from: number, to: number) {
    change(moveVideo(draft, from, to));
    setStart(to);
  }

  return (
    <>
      <Group justify="space-between" gap="xs">
        <h3>播放顺序 · {total} 个视频</h3>
        {draft.coverId ? (
          <Button variant="subtle" onClick={() => change({ ...draft, coverId: "" })}>
            封面跟随第一项
          </Button>
        ) : (
          total > 0 && <small>封面跟随第一项</small>
        )}
      </Group>
      {total >= maxItems ? (
        <Notice>已达到 5000 个视频的上限。</Notice>
      ) : (
        <VideoPicker
          exclude={new Set(draft.items)}
          onPick={(item) => {
            change(appendVideo(draft, item.id));
            setStart(total);
          }}
        />
      )}
      {videos.isError && (
        <Notice kind="warning" action={{ label: "重试", onClick: () => void videos.refetch() }}>
          未能读取视频信息，片单条目已保留。
        </Notice>
      )}
      {total > 0 && (
        <ol className="playlistMembers" start={offset + 1}>
          {page.map((id, index) => {
            const i = offset + index;
            const item = videos.data?.get(id);
            const title = item ? videoTitle(item) : videos.isPending ? "正在读取…" : "视频不可用";
            const label = "第 " + (i + 1) + " 项";
            return (
              <li key={id}>
                <span aria-hidden>{i + 1}</span>
                <div>
                  <strong>{title}</strong>
                  <small>
                    {draft.coverId === id && "封面 · "}
                    {draft.currentId === id && "上次播放 · "}
                    {item ? item.path || item.libraryName : id}
                  </small>
                </div>
                {item && <VideoArtwork item={item} className="playlistThumb" />}
                <Group gap={4} wrap="nowrap" className="playlistActions">
                  <ActionIcon
                    aria-label={"上移" + label}
                    title="上移"
                    disabled={i === 0}
                    onClick={() => move(i, i - 1)}
                    size="lg"
                  >
                    <ArrowUp size={17} />
                  </ActionIcon>
                  <ActionIcon
                    aria-label={"下移" + label}
                    title="下移"
                    disabled={i === total - 1}
                    onClick={() => move(i, i + 1)}
                    size="lg"
                  >
                    <ArrowDown size={17} />
                  </ActionIcon>
                  <Menu position="bottom-end" shadow="md">
                    <Menu.Target>
                      <ActionIcon aria-label={"管理" + label} title="更多操作" size="lg">
                        <Ellipsis size={18} />
                      </ActionIcon>
                    </Menu.Target>
                    <Menu.Dropdown>
                      <Menu.Item
                        leftSection={<Image size={16} />}
                        disabled={!item || draft.coverId === id}
                        onClick={() => change({ ...draft, coverId: id })}
                      >
                        设为封面
                      </Menu.Item>
                      <Menu.Item disabled={i === 0} onClick={() => move(i, 0)}>
                        移至开头
                      </Menu.Item>
                      <Menu.Item disabled={i === total - 1} onClick={() => move(i, total - 1)}>
                        移至末尾
                      </Menu.Item>
                      <Menu.Item
                        color="red"
                        leftSection={<X size={16} />}
                        onClick={() => change(removeVideo(draft, id))}
                      >
                        移出片单
                      </Menu.Item>
                    </Menu.Dropdown>
                  </Menu>
                </Group>
              </li>
            );
          })}
        </ol>
      )}
      {total > pageSize && (
        <Pager
          label="片单视频分页"
          offset={offset}
          total={total}
          pageSize={pageSize}
          onChange={setStart}
        />
      )}
    </>
  );
}
