import { useState } from "react";
import { Button, Group, Modal, Stack, TextInput } from "@mantine/core";
import { Notice } from "../../ui/Notice";
import { catalogFilters, filterSummary } from "./filters";
import type { CatalogFilterValues } from "./filters";
import { maxNameLength, readViews, updateViews, viewsKey } from "./storage";

type Props = {
  libraryId: string;
  grouped: boolean;
  local: boolean;
  current: CatalogFilterValues;
  apply: (filters: CatalogFilterValues) => void;
};

export function SavedFilters({
  opened,
  close,
  ...props
}: Props & { opened: boolean; close: () => void }) {
  return (
    <Modal
      opened={opened}
      onClose={close}
      title="常用筛选"
      closeButtonProps={{ "aria-label": "关闭" }}
    >
      <FilterList {...props} />
    </Modal>
  );
}

function FilterList({ libraryId, grouped, local, current, apply }: Props) {
  const key = viewsKey(libraryId, grouped);
  const [views, setViews] = useState(() => {
    try {
      return readViews(key);
    } catch {
      return undefined;
    }
  });
  const [failed, setFailed] = useState(false);
  const [draft, setDraft] = useState("");
  const [removing, setRemoving] = useState("");
  const name = draft.trim();
  const existing = views?.some((view) => view.name === name);

  function persist(label: string, filters?: CatalogFilterValues) {
    try {
      setViews(updateViews(key, label, filters));
    } catch {
      setFailed(true);
      return;
    }
    setFailed(false);
    setRemoving("");
    if (filters) apply(filters);
  }

  return (
    <Stack gap="md">
      <div>
        <Group justify="space-between" gap="xs">
          <h3>当前条件</h3>
          <Button variant="subtle" onClick={() => apply(catalogFilters({}, grouped, local))}>
            重置筛选
          </Button>
        </Group>
        <p>{filterSummary(current)}</p>
      </div>
      {!views || failed ? (
        <Notice kind="error">无法读写常用筛选，请检查浏览器的本地存储权限和可用空间。</Notice>
      ) : null}
      {views && (
        <>
          <form
            onSubmit={(event) => {
              event.preventDefault();
              if (name) persist(name, current);
            }}
          >
            <Group align="end" gap="xs">
              <TextInput
                flex={1}
                miw={140}
                label="筛选名称"
                maxLength={maxNameLength}
                value={draft}
                onChange={(event) => setDraft(event.currentTarget.value)}
              />
              <Button type="submit" disabled={!name}>
                {existing ? "更新并应用" : "保存并应用"}
              </Button>
            </Group>
            <p>仅存于此浏览器，适用于本库{grouped ? "作品" : "文件"}列表。</p>
          </form>
          <div>
            <h3>已保存 · {views.length}</h3>
            {views.map((view) => {
              const filters = catalogFilters(view, grouped, local);
              const confirm = removing === view.name;
              return (
                <div key={view.name} className="line">
                  <div>
                    <strong>{view.name}</strong>
                    <p>{filterSummary(filters)}</p>
                  </div>
                  <Group gap={4} wrap="nowrap" flex="none">
                    {confirm ? (
                      <Button variant="default" onClick={() => setRemoving("")}>
                        取消
                      </Button>
                    ) : (
                      <Button
                        variant="light"
                        aria-label={"应用筛选 " + view.name}
                        onClick={() => apply(filters)}
                      >
                        应用
                      </Button>
                    )}
                    <Button
                      variant={confirm ? "filled" : "subtle"}
                      color="red"
                      aria-label={(confirm ? "确认删除筛选 " : "删除筛选 ") + view.name}
                      onClick={() => (confirm ? persist(view.name) : setRemoving(view.name))}
                    >
                      {confirm ? "确认删除" : "删除"}
                    </Button>
                  </Group>
                </div>
              );
            })}
          </div>
        </>
      )}
    </Stack>
  );
}
