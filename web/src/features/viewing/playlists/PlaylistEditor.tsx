import { Code, ConnectError } from "@connectrpc/connect";
import { Button, Drawer, Group, Stack, Switch, Textarea, TextInput } from "@mantine/core";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { api } from "../../../api/client";
import type { Playlist } from "../../../gen/mymedia/v1/system_pb";
import { message } from "../../common/message";
import { Notice } from "../../ui/Notice";
import { newId } from "../../common/id";
import { copyPlaylist, playlistErrors } from "./model";
import { PlaylistMembers } from "./PlaylistMembers";

type Props = {
  original: Playlist;
  onClose: (feedback?: string) => void;
};

export function PlaylistEditor({ original, onClose }: Props) {
  // Never rebase a draft on a refreshed revision. An explicit copy gets a new
  // ID once, so retrying a save after an interrupted response remains safe.
  const [draft, setDraft] = useState(original);
  const cache = useQueryClient();
  const refresh = () => cache.invalidateQueries({ queryKey: ["viewing", "shelf"] });
  const mutation = useMutation({
    networkMode: "always",
    mutationFn: (action: "save" | "delete") =>
      api.shelf(
        {
          action,
          playlist: action === "delete" ? { id: original.id, revision: original.revision } : draft,
        },
        { timeoutMs: 15000 },
      ),
    onSuccess: async (_, action) => {
      await refresh();
      onClose(
        action === "delete"
          ? "已删除片单「" + original.title + "」"
          : "已保存片单「" + draft.title.trim() + "」",
      );
    },
    onError: () => refresh(),
  });
  const busy = mutation.isPending;
  const dirty = draft !== original;
  const errors = playlistErrors(draft);
  const conflict = mutation.error instanceof ConnectError && mutation.error.code === Code.Aborted;

  function close() {
    if (!busy && (!dirty || window.confirm("放弃未保存的片单修改？"))) onClose();
  }

  return (
    <Drawer
      opened
      position="right"
      size="xl"
      title={draft.revision ? "编辑片单" : "新建片单"}
      closeButtonProps={{ "aria-label": "关闭片单编辑器", disabled: busy }}
      onClose={close}
    >
      <fieldset disabled={busy} className="playlistEditor">
        <Stack>
          <TextInput
            label="片单名称"
            required
            data-autofocus
            value={draft.title}
            error={draft.title && errors.title}
            onChange={(e) => setDraft({ ...draft, title: e.currentTarget.value })}
          />
          <Textarea
            label="简介"
            rows={2}
            value={draft.summary}
            error={errors.summary}
            onChange={(e) => setDraft({ ...draft, summary: e.currentTarget.value })}
          />
          <Switch
            label="置顶片单"
            checked={draft.pinned}
            onChange={(e) => setDraft({ ...draft, pinned: e.currentTarget.checked })}
          />
          <PlaylistMembers draft={draft} change={setDraft} />
        </Stack>
        <Stack className="playlistFooter" gap="xs">
          {errors.items && <Notice kind="error">{errors.items}</Notice>}
          {mutation.isError && (
            <Notice
              kind="error"
              action={
                conflict
                  ? {
                      label: "转为新片单",
                      onClick: () => {
                        setDraft(copyPlaylist(draft, newId()));
                        mutation.reset();
                      },
                    }
                  : undefined
              }
            >
              {message(mutation.error)}。
              {conflict ? "草稿已保留，可转为新片单后另存。" : "请核对后重试。"}
            </Notice>
          )}
          <Group gap="xs" justify="end">
            {draft.revision > 0 && (
              <Button
                variant="subtle"
                color="red"
                mr="auto"
                loading={busy && mutation.variables === "delete"}
                onClick={() => {
                  if (
                    window.confirm("删除片单「" + original.title + "」？视频文件和观看记录会保留。")
                  )
                    mutation.mutate("delete");
                }}
              >
                删除片单
              </Button>
            )}
            <Button variant="default" onClick={close}>
              取消
            </Button>
            <Button
              disabled={!dirty || !!Object.keys(errors).length}
              loading={busy && mutation.variables === "save"}
              onClick={() => mutation.mutate("save")}
            >
              保存片单
            </Button>
          </Group>
        </Stack>
      </fieldset>
    </Drawer>
  );
}
