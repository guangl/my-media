import { Button, Group, Modal, Progress, Stack } from "@mantine/core";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { CircleCheck, Clock3, EyeOff, RefreshCw } from "lucide-react";
import { useState } from "react";
import { api } from "../../../api/client";
import type { CatalogItem } from "../../../gen/mymedia/v1/system_pb";
import { message } from "../../common/message";
import { states } from "../../libraries/options";
import { EmptyState } from "../../ui/EmptyState";
import { FilterChips } from "../../ui/FilterChips";
import { Notice } from "../../ui/Notice";
import { Panel } from "../../ui/Panel";
import { AddBookmark } from "../bookmarks/AddBookmark";
import { formatTime, videoTitle } from "../shared/format";
import { useVideos } from "../shared/shelf";
import { VideoArtwork } from "../shared/VideoArtwork";
import "./continuing.css";

const shelves = [
  { value: "continuing", label: "继续观看", empty: "暂无未看完的视频" },
  { value: "nextUp", label: "下一集", empty: "暂无可接着看的下一集" },
  { value: "following", label: "追剧更新", empty: "关注的剧集暂无未开始的新集" },
] as const;

type Shelf = (typeof shelves)[number]["value"];
type Edit = { item: CatalogItem; action: "dismiss" | "mark" };

export function Continuing() {
  const client = useQueryClient();
  const [shelf, setShelf] = useState<Shelf>("continuing");
  const [edit, setEdit] = useState<Edit>();
  const home = useQuery({
    networkMode: "always",
    queryKey: ["viewing", "shelf", "home"],
    queryFn: ({ signal }) => api.shelf({ action: "home" }, { signal, timeoutMs: 15000 }),
  });
  const ids = home.data?.[shelf] ?? [];
  const videos = useVideos(ids);
  const busy = home.isFetching || videos.isFetching;
  const refresh = () =>
    Promise.all([
      client.invalidateQueries({ queryKey: ["viewing", "shelf", "home"] }),
      client.invalidateQueries({ queryKey: ["viewing", "videos"] }),
    ]);
  const change = useMutation({
    networkMode: "always",
    mutationFn: async ({ action, item }: Edit) => {
      if (action === "dismiss") {
        await api.shelf({ action, itemId: item.id }, { timeoutMs: 15000 });
      } else {
        const reply = await api.watchState(
          {
            action,
            itemId: item.id,
            scope: "item",
            watched: true,
          },
          { timeoutMs: 15000 },
        );
        return reply.affected;
      }
    },
    onSuccess: async () => {
      await refresh();
      setEdit(undefined);
    },
  });
  const close = () => {
    if (change.isPending) return;
    setEdit(undefined);
    change.reset();
  };
  const dismissing = edit?.action === "dismiss";
  return (
    <Panel
      title="观看进度"
      icon={Clock3}
      actions={
        <Button
          variant="default"
          loading={busy}
          leftSection={<RefreshCw size={16} aria-hidden />}
          onClick={() => {
            change.reset();
            void refresh();
          }}
        >
          刷新
        </Button>
      }
    >
      <Stack gap="md">
        <FilterChips
          label="进度列表"
          options={shelves}
          value={shelf}
          onChange={(value) => {
            change.reset();
            setShelf(value);
          }}
        />
        {change.isSuccess &&
          (change.data === 0 ? (
            <Notice kind="warning">进度已变化，未标记为已看。</Notice>
          ) : (
            <Notice kind="success">
              {change.variables.action === "dismiss"
                ? "已移出继续观看，保留原有进度。"
                : "已标记为已看。"}
            </Notice>
          ))}
        {home.isError || videos.isError ? (
          <Notice kind="error" action={{ label: "重试", onClick: () => void refresh() }}>
            无法读取观看进度。
          </Notice>
        ) : home.isPending || (ids.length > 0 && videos.isPending) ? (
          <Notice>正在读取观看进度…</Notice>
        ) : !ids.length ? (
          <EmptyState icon={Clock3}>
            {shelves.find((entry) => entry.value === shelf)?.empty}
          </EmptyState>
        ) : (
          <div className="continuingGrid">
            {ids.map((id) => {
              const item = videos.data?.get(id);
              return item ? (
                <VideoCard
                  key={id}
                  item={item}
                  continuing={shelf === "continuing"}
                  onEdit={(action) => {
                    change.reset();
                    setEdit({ item, action });
                  }}
                />
              ) : (
                <Notice key={id} kind="warning">
                  视频已不可用，请刷新列表。
                </Notice>
              );
            })}
          </div>
        )}
      </Stack>
      {edit && (
        <Modal
          opened
          centered
          title={dismissing ? "移出继续观看？" : "标记为已看？"}
          onClose={close}
          closeButtonProps={{ "aria-label": "关闭" }}
        >
          <Stack>
            <strong className="progressTarget">{videoTitle(edit.item)}</strong>
            <p>
              {dismissing
                ? "所有设备的「继续观看」都会隐藏此视频。进度和观看记录保留，再次播放后会重新出现。"
                : "将重置此视频的续播位置，并同步到所有设备。共享进度的版本也会标记为已看，观看记录保留。"}
            </p>
            {change.isError && (
              <Notice kind="error">{message(change.error)}。请刷新后核对进度。</Notice>
            )}
            <Group justify="flex-end">
              <Button data-autofocus variant="default" disabled={change.isPending} onClick={close}>
                取消
              </Button>
              <Button
                disabled={change.isError}
                loading={change.isPending}
                onClick={() => change.mutate(edit)}
              >
                {dismissing ? "确认移出" : "确认标记"}
              </Button>
            </Group>
          </Stack>
        </Modal>
      )}
    </Panel>
  );
}

function VideoCard({
  item,
  continuing,
  onEdit,
}: {
  item: CatalogItem;
  continuing: boolean;
  onEdit: (action: Edit["action"]) => void;
}) {
  const title = videoTitle(item);
  const position = item.progress?.position ?? 0;
  const duration = item.progress?.duration || item.measuredSeconds;
  return (
    <article className="continuingCard" aria-label={title}>
      <VideoArtwork item={item} />
      <div>
        <p>
          {[
            item.libraryName,
            item.videoResolution.toUpperCase(),
            !item.playable && states[item.state],
          ]
            .filter(Boolean)
            .join(" · ")}
        </p>
        <h3>
          <Link to="/catalog" search={{ library: item.libraryId, files: "1", item: item.id }}>
            {title}
          </Link>
        </h3>
        <p>
          {position > 0 ? "已看 " + formatTime(position) : "未开始"}
          {duration > 0 && " / " + formatTime(duration)}
        </p>
        {duration > 0 && position > 0 && (
          <Progress
            value={Math.min(100, (100 * position) / duration)}
            size={5}
            aria-label={title + " 播放进度"}
          />
        )}
      </div>
      <Group gap={0} className="progressActions">
        {continuing && <AddBookmark itemId={item.id} position={position} title={title} />}
        <Button
          variant="subtle"
          leftSection={<CircleCheck size={16} aria-hidden />}
          onClick={() => onEdit("mark")}
        >
          标为已看
        </Button>
        {continuing && (
          <Button
            variant="subtle"
            color="red"
            leftSection={<EyeOff size={16} aria-hidden />}
            onClick={() => onEdit("dismiss")}
          >
            移出续播
          </Button>
        )}
      </Group>
    </article>
  );
}
