import { useState } from "react";
import { Button, Group, Menu, Modal, Select, Text, Tooltip } from "@mantine/core";
import { Bookmark, Download, Ellipsis, ListFilter, RefreshCw, X } from "lucide-react";
import type { CatalogItem, Library } from "../../gen/mymedia/v1/system_pb";
import { InventoryExport } from "./inventory/InventoryExport";
import { CriteriaDialog } from "./criteria/CriteriaDialog";
import { updateCriterion } from "./criteria/model";
import { SavedFilters } from "./savedFilters/SavedFilters";
import { SearchField } from "../ui/SearchField";
import type { useLibraryCatalog } from "./useLibraryCatalog";
import type { useCatalogTable } from "./useCatalogTable";

type Props = {
  lib: Library;
  selection: CatalogItem[];
  catalog: ReturnType<typeof useLibraryCatalog>;
  table: ReturnType<typeof useCatalogTable>;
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
  local,
  scanTip,
  busy,
  rescan,
  reset,
  clearNotice,
}: Props) {
  // Keep the draft local so typing never rebuilds the grid or changes a selection.
  const [search, setSearch] = useState(catalog.query);
  const [exporting, setExporting] = useState(false);
  const [criteriaOpen, showCriteria] = useState(false);
  const [presetsOpen, showPresets] = useState(false);
  const {
    items,
    grouped,
    active,
    filters,
    setFilters,
    captionChoices,
    filterScope,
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
              w="min(12.5rem, 50vw)"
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
        {!local && (
          <Button
            type="button"
            variant={active.length ? "light" : "default"}
            leftSection={<ListFilter size={17} aria-hidden />}
            aria-haspopup="dialog"
            disabled={busy}
            onClick={() => showCriteria(true)}
          >
            组合筛选
          </Button>
        )}
        <Group gap={6} wrap="nowrap">
          <Button type="submit" variant="filled">
            查询
          </Button>
          {!grouped && (
            <Select
              aria-label="排序方式"
              allowDeselect={false}
              value={sort}
              w="10.5rem"
              data={filterScope.sorts}
              onChange={(next) => {
                setOrder(next ?? "");
                clearNotice();
              }}
            />
          )}
          <Tooltip label="常用筛选" withArrow>
            <Button
              type="button"
              variant="default"
              aria-label="常用筛选"
              aria-haspopup="dialog"
              disabled={busy}
              onClick={() => showPresets(true)}
            >
              <Bookmark size={18} aria-hidden />
              <Text span inherit visibleFrom="sm" ml={6}>
                常用筛选
              </Text>
            </Button>
          </Tooltip>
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
      {active.length > 0 && (
        <Group gap={6} mb="md" aria-label="已应用的组合筛选" role="group">
          {active.map(({ key, label }) => (
            <Button
              key={key}
              type="button"
              variant="light"
              aria-label={"移除条件“" + label + "”"}
              rightSection={<X size={15} aria-hidden />}
              onClick={() => {
                reset();
                setFilters(updateCriterion(filters, key, null));
              }}
            >
              {label}
            </Button>
          ))}
        </Group>
      )}
      <Modal
        title="组合筛选"
        opened={criteriaOpen}
        onClose={() => showCriteria(false)}
        size="lg"
        closeButtonProps={{ "aria-label": "关闭组合筛选" }}
        centered
      >
        {criteriaOpen && (
          <CriteriaDialog
            initial={filters}
            apply={(next) => {
              reset();
              setFilters(next);
              showCriteria(false);
            }}
          />
        )}
      </Modal>
      <Modal
        title="常用筛选"
        opened={presetsOpen}
        onClose={() => showPresets(false)}
        closeButtonProps={{ "aria-label": "关闭" }}
        centered
      >
        {presetsOpen && (
          <SavedFilters
            key={filterScope.key}
            scope={filterScope}
            current={{
              query: search.trim(),
              caption,
              missingOnly: grouped && missingOnly,
              sort: grouped ? "" : sort,
              criteria: active.length ? filters : undefined,
            }}
            draft={search.trim() !== catalog.query}
            apply={(next) => {
              reset();
              setSearch(next.query);
              setQuery(next.query);
              setCaption(next.caption);
              setFilters(next.criteria ?? {});
              if (grouped) setMissingOnly(next.missingOnly);
              else setOrder(next.sort);
              showPresets(false);
            }}
          />
        )}
      </Modal>
      {!grouped && sort.startsWith("filmed_") && <p>没有拍摄日期时按发行日期或年份排序。</p>}
    </>
  );
}
