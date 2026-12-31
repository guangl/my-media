import { useEffect, useRef, useState } from "react";
import { Button, Group, Modal, Radio, Stack, Text } from "@mantine/core";
import type { CatalogItem, Library } from "../../../gen/mymedia/v1/system_pb";
import { Notice } from "../../ui/Notice";
import type { useLibraryCatalog } from "../useLibraryCatalog";
import { privateLibrary } from "../../libraries/privacy";
import { inventoryCsv } from "./csv";

export function InventoryExport({
  catalog,
  pendingSearch,
  selection,
  lib,
  close,
}: {
  catalog: ReturnType<typeof useLibraryCatalog>;
  pendingSearch: boolean;
  selection: CatalogItem[];
  lib: Library;
  close: () => void;
}) {
  const { grouped, missingOnly, fetchPage } = catalog;
  const selectable = !grouped && selection.length > 0;
  const [scope, choose] = useState(selectable ? "selected" : "all");
  const [progress, report] = useState("");
  const [error, setError] = useState("");
  const [done, finish] = useState("");
  const active = useRef<AbortController | null>(null);
  useEffect(() => () => active.current?.abort(), []);

  function cancel() {
    active.current?.abort();
    close();
  }

  async function download() {
    if (active.current) return;
    const controller = new AbortController();
    active.current = controller;
    const { signal } = controller;
    setError("");
    try {
      const { blob, count, skipped } = await inventoryCsv({
        grouped,
        missingOnly,
        signal,
        selection: scope === "selected" ? selection : undefined,
        fetchPage: (after, signal, gaps) => fetchPage(after, signal, { gaps, compact: true }),
        progress: (page, gaps) =>
          report("正在读取" + (gaps ? "缺集记录" : "清单") + "第 " + page + " 页…"),
      });
      if (signal.aborted) return;
      if (count) {
        const link = document.createElement("a");
        const url = URL.createObjectURL(blob);
        link.href = url;
        link.download = grouped ? "片屿-作品清单.csv" : "片屿-文件清单.csv";
        window.setTimeout(() => URL.revokeObjectURL(url), 30000);
        link.click();
      }
      finish(
        (count ? "已生成 " + count + " 条记录。" : "没有可导出的记录。") +
          (skipped ? "已跳过 " + skipped + " 条私密记录。" : ""),
      );
    } catch {
      if (!signal.aborted) setError("清单生成失败，请检查连接后重试。");
    } finally {
      active.current = null;
      if (!signal.aborted) report("");
    }
  }

  const blocked = privateLibrary(lib) || catalog.first?.provider === "av";
  return (
    <Modal centered opened title="导出清单" onClose={cancel}>
      <Stack>
        {blocked ? (
          <Notice>为保护隐私，含私密目录的媒体库不支持导出。</Notice>
        ) : done ? (
          <Notice>{done}</Notice>
        ) : (
          <>
            <Text>
              {grouped
                ? "导出当前筛选下的全部作品，包含季号、集数、缺集和异常文件数。"
                : "每个文件一行，包含名称、集号、画质、编码和字幕状态。清单会跳过私密记录，省略文件路径。"}
            </Text>
            {selectable ? (
              <Radio.Group value={scope} onChange={choose} aria-label="导出范围">
                <Stack gap="xs">
                  <Radio
                    value="selected"
                    disabled={!!progress}
                    label={"已选文件（" + selection.length + " 项）"}
                  />
                  <Radio value="all" disabled={!!progress} label="当前筛选的全部文件" />
                </Stack>
              </Radio.Group>
            ) : (
              !grouped && <Text size="sm">将导出当前筛选的全部文件，包含未加载的页面。</Text>
            )}
            {pendingSearch && scope === "all" && (
              <Notice kind="warning">查找内容尚未提交。导出沿用上次查询条件。</Notice>
            )}
            {progress && <Notice>{progress}</Notice>}
            {error && <Notice kind="error">{error}</Notice>}
          </>
        )}
        <Group justify="end">
          <Button variant="default" onClick={cancel}>
            {done || blocked ? "关闭" : progress ? "取消导出" : "取消"}
          </Button>
          {!done && !blocked && (
            <Button loading={!!progress} onClick={() => void download()}>
              下载 CSV
            </Button>
          )}
        </Group>
      </Stack>
    </Modal>
  );
}
