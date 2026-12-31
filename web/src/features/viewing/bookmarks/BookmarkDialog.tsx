import { Code, ConnectError } from "@connectrpc/connect";
import { Button, Group, Modal, SimpleGrid, Stack, Textarea, TextInput } from "@mantine/core";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { api } from "../../../api/client";
import { message } from "../../common/message";
import { Notice } from "../../ui/Notice";
import { newId } from "../../common/id";
import { draftFor, markTime, validateMark } from "./model";
import type { Mark } from "./model";

export const bookmarkKey = ["viewing", "bookmarks"];

export function BookmarkDialog({
  mark,
  deleting = false,
  onClose,
}: {
  mark: Mark;
  deleting?: boolean;
  onClose: (saved: boolean) => void;
}) {
  const client = useQueryClient();
  const [draft, setDraft] = useState(() => draftFor(mark));
  const [copyId, setCopyId] = useState("");
  const { errors, value } = validateMark(mark, draft);
  const mutation = useMutation({
    networkMode: "always",
    mutationFn: (bookmark: Mark) =>
      api.watchState(
        { action: deleting ? "deleteBookmark" : "saveBookmark", bookmark },
        { timeoutMs: 15000 },
      ),
    onSuccess: () => {
      void client.invalidateQueries({ queryKey: bookmarkKey });
      onClose(true);
    },
    onError: (error) => {
      if (error instanceof ConnectError && error.code === Code.FailedPrecondition) {
        // Never silently rebase a stale edit or delete. A copy needs its own stable retry ID.
        if (!deleting) setCopyId(newId());
        void client.invalidateQueries({ queryKey: bookmarkKey });
      }
    },
  });
  const busy = mutation.isPending;
  const conflict =
    mutation.error instanceof ConnectError && mutation.error.code === Code.FailedPrecondition;
  const title = deleting ? "删除书签" : mark.revision ? "编辑书签" : "添加书签";
  function cancel() {
    if (!busy) onClose(false);
  }
  return (
    <Modal
      opened
      centered
      title={title}
      onClose={cancel}
      withCloseButton={!busy}
      closeButtonProps={{ "aria-label": "关闭" }}
      closeOnClickOutside={false}
    >
      <form
        onSubmit={(event) => {
          event.preventDefault();
          if (busy) return;
          if (deleting) {
            if (!conflict) mutation.mutate(mark);
          } else if (value) {
            mutation.mutate(copyId ? { ...value, id: copyId, revision: 0 } : value);
          }
        }}
      >
        <Stack gap="md">
          <div>
            <h3>{mark.title || "未命名视频"}</h3>
            {deleting ? (
              <>
                <p>
                  {markTime(mark)} {mark.name}
                </p>
                <p>删除后无法恢复。视频和观看进度会保留。</p>
              </>
            ) : (
              <p>输入秒数或时分秒，例如 75.5 或 01:15.5。结束时间留空可标记一个时间点。</p>
            )}
          </div>
          {!deleting && (
            <>
              <SimpleGrid cols={2} spacing="sm">
                <TextInput
                  label="开始时间"
                  data-autofocus
                  value={draft.start}
                  onChange={(event) => setDraft({ ...draft, start: event.currentTarget.value })}
                  error={errors.start}
                  disabled={busy}
                  required
                />
                <TextInput
                  label="结束时间"
                  placeholder="可选"
                  value={draft.end}
                  onChange={(event) => setDraft({ ...draft, end: event.currentTarget.value })}
                  error={errors.end}
                  disabled={busy}
                />
              </SimpleGrid>
              <TextInput
                label="书签名称"
                placeholder="可选，最多 120 个字符"
                value={draft.name}
                onChange={(event) => setDraft({ ...draft, name: event.currentTarget.value })}
                error={errors.name}
                disabled={busy}
              />
              <Textarea
                label="备注"
                placeholder="可选，最多 2000 个字符"
                rows={3}
                value={draft.note}
                onChange={(event) => setDraft({ ...draft, note: event.currentTarget.value })}
                error={errors.note}
                disabled={busy}
              />
            </>
          )}
          {conflict ? (
            <Notice kind="warning">
              {deleting
                ? "书签已更改，请关闭窗口，核对最新内容后再删除。"
                : "书签已更改。已保留本次编辑，可以另存为新书签。"}
            </Notice>
          ) : (
            mutation.isError && <Notice kind="error">{message(mutation.error)}</Notice>
          )}
          <Group justify="flex-end" gap="xs">
            <Button
              type="button"
              variant="default"
              data-autofocus={deleting || undefined}
              disabled={busy}
              onClick={cancel}
            >
              取消
            </Button>
            {deleting ? (
              <Button type="submit" color="red" loading={busy} disabled={conflict}>
                确认删除
              </Button>
            ) : (
              <Button type="submit" loading={busy} disabled={!value}>
                {copyId ? "另存为新书签" : "保存书签"}
              </Button>
            )}
          </Group>
        </Stack>
      </form>
    </Modal>
  );
}
