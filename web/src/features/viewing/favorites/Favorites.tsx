import { create } from "@bufbuild/protobuf";
import { ConnectError } from "@connectrpc/connect";
import { Button, Group, Modal, Stack } from "@mantine/core";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Film, Heart, Plus, RefreshCw, Theater, UserRound } from "lucide-react";
import { useState } from "react";
import { api } from "../../../api/client";
import { FavoriteSchema } from "../../../gen/mymedia/v1/system_pb";
import type { CatalogItem, Favorite } from "../../../gen/mymedia/v1/system_pb";
import { message } from "../../common/message";
import { info } from "../../libraries/fields";
import { EmptyState } from "../../ui/EmptyState";
import { FilterChips } from "../../ui/FilterChips";
import { Notice } from "../../ui/Notice";
import { Pager } from "../../ui/Pager";
import { Panel } from "../../ui/Panel";
import { SearchField } from "../../ui/SearchField";
import { videoTitle } from "../shared/format";
import { shelfOptions, useVideos } from "../shared/shelf";
import { VideoArtwork } from "../shared/VideoArtwork";
import { VideoPicker } from "../shared/VideoPicker";
import { RelatedWorks, WorkLink } from "./RelatedWorks";
import { creditSource, favoriteKey, favoritePage, pageSize } from "./model";
import type { Category } from "./model";
import "./favorites.css";

type Change = {
  action: "favorite" | "unfavorite";
  favorite: Favorite;
  item?: CatalogItem;
};
type Dialog = { action: "pick" } | { action: "credits"; favorite: Favorite } | Change;

function describe(favorite: Favorite, item?: CatalogItem) {
  if (favorite.kind === "work") {
    if (!item) return favorite.itemId;
    const year = info(item, "date").match(/^\d{4}/)?.[0];
    return [item.libraryName, year, item.episode && videoTitle(item)].filter(Boolean).join(" · ");
  }
  return [favorite.kind === "person" ? "人物" : "角色", creditSource(favorite)]
    .filter(Boolean)
    .join(" · ");
}

export function Favorites() {
  const client = useQueryClient();
  const shelf = useQuery(shelfOptions);
  const favorites = shelf.data?.favorites ?? [];
  const [category, setCategory] = useState<Category>("all");
  const [search, setSearch] = useState("");
  const [offset, setOffset] = useState(0);
  const [dialog, setDialog] = useState<Dialog>();
  const page = favoritePage(favorites, category, search, offset);
  const videos = useVideos(page.ids);

  const refresh = () =>
    Promise.all([
      client.invalidateQueries({ queryKey: ["viewing", "shelf"] }),
      client.invalidateQueries({ queryKey: ["viewing", "videos"] }),
    ]);
  const change = useMutation({
    networkMode: "always",
    mutationFn: async ({ action, favorite }: Change) => {
      const reply = await api.shelf({ action, favorite }, { timeoutMs: 15000 });
      const exists = reply.favorites.some((row) => favoriteKey(row) === favoriteKey(favorite));
      if (exists !== (action === "favorite"))
        throw new ConnectError("收藏已发生变化，请刷新后重试。");
    },
    onSuccess: async (_, { action }) => {
      await refresh();
      if (action === "favorite") {
        setCategory("all");
        setSearch("");
        setOffset(0);
      }
      setDialog(undefined);
    },
  });
  const close = () => {
    if (!change.isPending) {
      setDialog(undefined);
      change.reset();
    }
  };
  const adding = dialog?.action === "favorite";
  return (
    <Panel
      title="我的收藏"
      icon={Heart}
      actions={
        <Group gap="xs">
          <Button
            variant="default"
            leftSection={<RefreshCw size={16} aria-hidden />}
            loading={shelf.isFetching || videos.isFetching}
            onClick={() => void refresh()}
          >
            刷新
          </Button>
          <Button
            leftSection={<Plus size={16} aria-hidden />}
            disabled={!shelf.isSuccess}
            onClick={() => setDialog({ action: "pick" })}
          >
            收藏作品
          </Button>
        </Group>
      }
    >
      <Stack gap="md">
        {change.isSuccess && !dialog && (
          <Notice kind="success" action={{ label: "关闭", onClick: () => change.reset() }}>
            {change.variables.action === "favorite" ? "已收藏作品" : "已取消收藏"}
          </Notice>
        )}
        {shelf.isError ? (
          <Notice kind="error" action={{ label: "重试", onClick: () => void refresh() }}>
            无法读取收藏
          </Notice>
        ) : shelf.isPending ? (
          <Notice>正在读取收藏…</Notice>
        ) : !favorites.length ? (
          <EmptyState icon={Heart}>还没有收藏</EmptyState>
        ) : (
          <>
            <Group justify="space-between" gap="sm">
              <FilterChips
                label="收藏类型"
                options={page.options}
                value={category}
                onChange={(kind) => {
                  setCategory(kind);
                  setOffset(0);
                }}
              />
              <SearchField
                aria-label="搜索收藏"
                placeholder="搜索名称或编号"
                value={search}
                onChange={(value) => {
                  setSearch(value);
                  setOffset(0);
                }}
              />
            </Group>
            {videos.isError && (
              <Notice kind="error" action={{ label: "重试", onClick: () => void videos.refetch() }}>
                无法读取作品详情
              </Notice>
            )}
            {!page.rows.length ? (
              <EmptyState>没有符合条件的收藏</EmptyState>
            ) : (
              <div>
                {page.rows.map((favorite) => {
                  const work = favorite.kind === "work";
                  const item = work ? videos.data?.get(favorite.itemId) : undefined;
                  const Icon = work ? Film : favorite.kind === "person" ? UserRound : Theater;
                  const title = favorite.name || "未命名作品";
                  return (
                    <article
                      className="viewFavoriteRow"
                      key={favoriteKey(favorite)}
                      aria-label={[title, creditSource(favorite)].filter(Boolean).join(" · ")}
                    >
                      <div className="viewFavoriteItem">
                        {item ? (
                          <VideoArtwork item={item} className="viewFavoriteImage" />
                        ) : (
                          <span className="viewFavoriteImage">
                            <Icon size={22} aria-hidden />
                          </span>
                        )}
                        <div>
                          <h3>{item ? <WorkLink item={item} /> : title}</h3>
                          <p>
                            {work && !item && videos.isSuccess
                              ? "媒体库中已找不到此条目"
                              : describe(favorite, item)}
                          </p>
                        </div>
                      </div>
                      <Group gap="xs">
                        {!work && (
                          <Button
                            variant="light"
                            onClick={() => setDialog({ action: "credits", favorite })}
                          >
                            关联作品
                          </Button>
                        )}
                        <Button
                          variant="subtle"
                          color="red"
                          disabled={work && !favorite.itemId}
                          onClick={() => setDialog({ action: "unfavorite", favorite, item })}
                        >
                          取消收藏
                        </Button>
                      </Group>
                    </article>
                  );
                })}
              </div>
            )}
            {page.total > pageSize && (
              <Pager
                label="收藏分页"
                pageSize={pageSize}
                offset={page.start}
                total={page.total}
                onChange={setOffset}
              />
            )}
          </>
        )}
      </Stack>
      {dialog?.action === "pick" ? (
        <Modal opened title="收藏作品" size="lg" onClose={close}>
          <VideoPicker
            worksOnly
            exclude={new Set(favorites.map((f) => f.itemId))}
            onPick={(item) =>
              setDialog({
                action: "favorite",
                favorite: create(FavoriteSchema, { kind: "work", itemId: item.id }),
                item,
              })
            }
          />
        </Modal>
      ) : dialog?.action === "credits" ? (
        <Modal opened title="关联作品" size="lg" onClose={close}>
          <RelatedWorks favorite={dialog.favorite} />
        </Modal>
      ) : (
        dialog && (
          <Modal
            opened
            centered
            title={adding ? "收藏作品" : "取消收藏"}
            onClose={close}
            withCloseButton={!change.isPending}
          >
            <Stack>
              <div>
                <h3>
                  {dialog.favorite.name ||
                    dialog.item?.series ||
                    (dialog.item && videoTitle(dialog.item)) ||
                    "未命名作品"}
                </h3>
                <p>{describe(dialog.favorite, dialog.item)}</p>
              </div>
              <p>
                {adding
                  ? "同一作品的不同分集只收藏一次。"
                  : "取消后，其他设备的收藏会同步更新。媒体文件和观看记录会保留。"}
              </p>
              {change.isError && <Notice kind="error">{message(change.error)}</Notice>}
              <Group justify="flex-end" gap="xs">
                <Button variant="default" disabled={change.isPending} onClick={close}>
                  {adding ? "取消" : "保留收藏"}
                </Button>
                <Button
                  color={adding ? undefined : "red"}
                  loading={change.isPending}
                  onClick={() => change.mutate(dialog)}
                >
                  {adding ? "确认收藏" : "确认取消"}
                </Button>
              </Group>
            </Stack>
          </Modal>
        )
      )}
    </Panel>
  );
}
