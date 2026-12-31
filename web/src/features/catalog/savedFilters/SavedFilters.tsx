import { useState } from "react";
import { ActionIcon, Button, Group, Stack, TextInput } from "@mantine/core";
import { Trash2 } from "lucide-react";
import { ActionNotice } from "../../ui/Notice";
import type { ActionFeedback } from "../../ui/Notice";
import { describe, nameLimit, readFilters, writeFilters } from "./model";
import type { Filters, Scope } from "./model";

type Props = {
  scope: Scope;
  current: Filters;
  draft: boolean;
  apply: (next: Filters) => void;
};

export function SavedFilters({ scope, current, draft, apply }: Props) {
  const [saved, setSaved] = useState(() => readFilters(scope));
  const [name, setName] = useState("");
  const [removing, remove] = useState("");
  const [notice, notify] = useState<ActionFeedback>();
  const label = name.trim();
  const duplicate = saved?.some((filter) => filter.name === label);

  function change(action: "save" | "delete") {
    // Read back other tabs' changes before editing this browser's list.
    const latest = readFilters(scope);
    if (latest && action === "save" && latest.some((filter) => filter.name === label)) {
      setSaved(latest);
      return;
    }
    const next =
      action === "save"
        ? [{ name: label, ...current }, ...(latest ?? [])]
        : latest?.filter((filter) => filter.name !== removing);
    if (!latest || !next || !writeFilters(scope, next)) {
      notify({ ok: false, text: "未能更新常用筛选，请检查浏览器存储权限和剩余空间。" });
      return;
    }
    setSaved(next);
    remove("");
    if (action === "save") {
      setName("");
      if (draft) apply(current);
    }
    notify({ ok: true, text: action === "save" ? "已保存当前筛选。" : "已删除常用筛选。" });
  }

  return (
    <Stack gap="md">
      <div>
        <strong>当前条件</strong>
        <p>{describe(current)}</p>
      </div>
      <form
        onSubmit={(event) => {
          event.preventDefault();
          if (label && !duplicate) change("save");
        }}
      >
        <Group align="end" gap="xs">
          <TextInput
            label="筛选名称"
            flex="1 1 10rem"
            placeholder="为当前条件命名"
            maxLength={nameLimit}
            value={name}
            onChange={(event) => {
              setName(event.currentTarget.value);
              notify(undefined);
            }}
          />
          <Button type="submit" disabled={!saved || !label || duplicate}>
            {draft ? "保存并查询" : "保存"}
          </Button>
        </Group>
        {duplicate && <p role="alert">已有同名筛选，请换个名称。</p>}
      </form>
      <ActionNotice result={notice} />
      <p>
        {saved
          ? "仅保存在当前浏览器，适用于本库的" + scope.view + "视图。"
          : "浏览器存储不可用，无法读取或保存常用筛选。"}
      </p>
      {saved?.map((filter) => (
        <Group key={filter.name} gap="xs" wrap="nowrap">
          <div style={{ flex: 1, minWidth: 0, overflowWrap: "anywhere" }}>
            <strong>{filter.name}</strong>
            <p>{describe(filter)}</p>
          </div>
          {removing === filter.name ? (
            <>
              <Button variant="subtle" onClick={() => remove("")}>
                取消
              </Button>
              <Button color="red" variant="light" onClick={() => change("delete")}>
                确认删除
              </Button>
            </>
          ) : (
            <>
              <Button
                variant="light"
                aria-label={"应用“" + filter.name + "”"}
                onClick={() => apply(filter)}
              >
                应用
              </Button>
              <ActionIcon
                size="lg"
                color="var(--danger)"
                aria-label={"删除“" + filter.name + "”"}
                onClick={() => remove(filter.name)}
              >
                <Trash2 size={17} aria-hidden />
              </ActionIcon>
            </>
          )}
        </Group>
      ))}
    </Stack>
  );
}
