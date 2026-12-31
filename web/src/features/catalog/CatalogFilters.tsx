import { useState } from "react";
import { Button, Group, Menu, Select, Tooltip } from "@mantine/core";
import { Download, Ellipsis, RefreshCw } from "lucide-react";
import type { CatalogItem, Library } from "../../gen/mymedia/v1/system_pb";
import { InventoryExport } from "./inventory/InventoryExport";
import { SearchField } from "../ui/SearchField";
import type { useLibraryCatalog } from "./useLibraryCatalog";
import type { useCatalogTable } from "./useCatalogTable";

type Props = {
  lib: Library;
  selection: CatalogItem[];
  catalog: ReturnType<typeof useLibraryCatalog>;
  table: ReturnType<typeof useCatalogTable>;
  work: boolean;
  local: boolean;
  scanTip: boolean;
  busy: boolean;
  rescan: () => void;
  reset: () => void;
  clearNotice: () => void;
};

export function CatalogFilters({
  lib,
  selection,
  catalog,
  table,
  work,
  local,
  scanTip,
  busy,
  rescan,
  reset,
  clearNotice,
}: Props) {
  // Keep the draft local so typing never rebuilds the grid or changes a selection.
  const [search, setSearch] = useState("");
  const [exporting, setExporting] = useState(false);
  const {
    items,
    grouped,
    captionChoices,
    caption,
    setCaption,
    missingOnly,
    setMissingOnly,
    setQuery,
    sort,
    setOrder,
  } = catalog;
  return (
    <>
      <form
        className="filters"
        onSubmit={(e) => {
          e.preventDefault();
          reset();
          setQuery(search.trim());
        }}
      >
        <div className="pair">
          <SearchField
            aria-label="查找"
            value={search}
            placeholder="名称、拼音、首字母、路径或来源 ID"
            onChange={setSearch}
          />
          {grouped && (
            <Select
              aria-label="作品范围"
              value={missingOnly ? "gaps" : "all"}
              data={[
                { value: "all", label: "全部作品" },
                { value: "gaps", label: "缺集" },
              ]}
              onChange={(next) => {
                setMissingOnly(next === "gaps");
                reset();
              }}
            />
          )}
        </div>
        {!local &&
          (captionChoices.length > 1 ? (
            <Select
              aria-label="中文字幕"
              value={caption}
              data={[{ value: "", label: "全部字幕状态" }, ...captionChoices]}
              onChange={(next) => {
                setCaption(next ?? "");
                reset();
              }}
            />
          ) : (
            caption && (
              <Button
                variant="subtle"
                onClick={() => {
                  setCaption("");
                  reset();
                }}
              >
                清除筛选 · {captionChoices[0]?.label}
              </Button>
            )
          ))}
        <Group gap={6}>
          <Button type="submit" variant="filled">
            查询
          </Button>
          {!grouped && (
            <Select
              aria-label="排序方式"
              allowDeselect={false}
              value={sort}
              data={[
                ...(work ? [{ value: "episode_asc", label: "集数顺序" }] : []),
                { value: "pinyin_asc", label: "名称 · 升序" },
                { value: "pinyin_desc", label: "名称 · 降序" },
                { value: "added_desc", label: "入库时间 · 最新" },
                { value: "added_asc", label: "入库时间 · 最早" },
                { value: "filmed_desc", label: "拍摄时间 · 最新" },
                { value: "filmed_asc", label: "拍摄时间 · 最早" },
              ]}
              onChange={(next) => {
                setOrder(next ?? "");
                clearNotice();
              }}
            />
          )}
          <Tooltip
            opened={scanTip}
            label={<span role="status">扫描已提交，可在概览页查看。</span>}
            withArrow
          >
            <span>
              <Menu position="bottom-end">
                <Menu.Target>
                  <Button variant="default" aria-label="更多操作">
                    <Ellipsis size={18} />
                  </Button>
                </Menu.Target>
                <Menu.Dropdown>
                  <Menu.Item leftSection={<RefreshCw size={15} />} disabled={busy} onClick={rescan}>
                    重新扫描
                  </Menu.Item>
                  {!grouped && (
                    <Menu.Item
                      disabled={!items.length}
                      onClick={() => table.toggleAllPageRowsSelected()}
                    >
                      {table.getIsAllPageRowsSelected() ? "取消全选" : "选择已加载"}
                    </Menu.Item>
                  )}
                  <Menu.Item
                    leftSection={<Download size={15} />}
                    disabled={!items.length && !selection.length}
                    onClick={() => setExporting(true)}
                  >
                    导出清单
                  </Menu.Item>
                </Menu.Dropdown>
              </Menu>
            </span>
          </Tooltip>
        </Group>
      </form>
      {exporting && (
        <InventoryExport
          key={JSON.stringify(catalog.key)}
          lib={lib}
          pendingSearch={search.trim() !== catalog.query}
          catalog={catalog}
          selection={selection}
          close={() => setExporting(false)}
        />
      )}
      {!grouped && sort.startsWith("filmed_") && <p>没有拍摄日期时按发行日期或年份排序。</p>}
    </>
  );
}
