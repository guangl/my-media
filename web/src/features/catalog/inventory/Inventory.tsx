import { Button, Group, Modal, Stack, Text } from "@mantine/core";
import { ClipboardList } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { api } from "../../../api/client";
import type { CatalogItem, Library } from "../../../gen/mymedia/v1/system_pb";
import { Notice } from "../../ui/Notice";
import { InventoryReport } from "./InventoryReport";
import { readInventory } from "./readInventory";
import { inventoryRow } from "./report";
import type { InventoryRow } from "./report";

type Props = {
  library: Library;
  blocked: boolean;
  selection: CatalogItem[];
  criteria: { key: string; value: string }[];
  query: string;
  context: string;
  literalSearch?: boolean;
};

export function Inventory(props: Props) {
  const [opened, setOpened] = useState(false);
  return (
    <>
      <Button
        variant="subtle"
        aria-haspopup="dialog"
        leftSection={<ClipboardList size={17} aria-hidden />}
        onClick={() => setOpened(true)}
      >
        {props.selection.length ? "盘点已选" : "片库盘点"}
      </Button>
      <Modal
        opened={opened}
        onClose={() => setOpened(false)}
        title={"片库盘点 · " + props.library.name}
        closeButtonProps={{ "aria-label": "关闭盘点" }}
        size="min(880px, 95vw)"
        radius="lg"
      >
        {opened && <InventorySession {...props} />}
      </Modal>
    </>
  );
}

function InventorySession({
  library,
  blocked,
  selection,
  criteria,
  query,
  context,
  literalSearch,
}: Props) {
  const [rows, show] = useState<InventoryRow[] | undefined>(() =>
    selection.length ? selection.map(inventoryRow) : undefined,
  );
  const [count, setCount] = useState<number>();
  const [failed, setFailed] = useState("");
  const [literal, setLiteral] = useState(!!literalSearch);
  const request = useRef<AbortController | null>(null);
  useEffect(() => () => request.current?.abort(), []);

  function cancel() {
    request.current?.abort();
    request.current = null;
    setCount(undefined);
  }

  async function start() {
    if (request.current) return;
    const controller = new AbortController();
    const { signal } = controller;
    request.current = controller;
    setCount(0);
    setFailed("");
    try {
      const result = await readInventory(
        (page) => api.catalog({ libraryId: library.id, query, ...page }, { signal }),
        signal,
        setCount,
        criteria,
      );
      if (!signal.aborted) {
        setLiteral(result.literalSearch);
        show(result.rows);
      }
    } catch {
      if (!signal.aborted) setFailed("盘点未完成。请检查连接或等片库更新完成后重试。");
    } finally {
      if (!signal.aborted) {
        request.current = null;
        setCount(undefined);
      }
    }
  }

  return (
    <Stack gap="md">
      <Text size="sm" c="var(--muted)" style={{ overflowWrap: "anywhere" }}>
        {selection.length
          ? "按勾选时的文件信息盘点"
          : context
            ? "筛选范围 · " + context
            : "本库全部文件"}
      </Text>
      {literal && <Notice>当前仅按原文匹配，拼音搜索结果可能不完整。</Notice>}
      {rows ? (
        <InventoryReport library={library.id} rows={rows} blocked={blocked} />
      ) : (
        <>
          <Text>
            按文件统计分辨率、资料和中文字幕状态，可筛选后导出
            CSV。逐页读取现有记录，大型媒体库可能需要几分钟。
          </Text>
          {failed && <Notice kind="error">{failed}</Notice>}
          {count === undefined ? (
            <Group justify="flex-end">
              <Button onClick={start}>{failed ? "重新盘点" : "开始盘点"}</Button>
            </Group>
          ) : (
            <Group justify="space-between">
              <span role="status">正在盘点，已读取 {count} 个文件</span>
              <Button variant="default" onClick={cancel}>
                取消盘点
              </Button>
            </Group>
          )}
        </>
      )}
    </Stack>
  );
}
