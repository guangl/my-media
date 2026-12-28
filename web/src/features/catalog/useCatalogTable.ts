import { useMemo } from "react";
import { useTable, functionalUpdate } from "@tanstack/react-table";
import type { CatalogItem } from "../../gen/mymedia/v1/system_pb";
import { catalogFeatures } from "./CatalogRows";
import { selectedRevisions } from "./catalogRowsState";
import type { ActionFeedback } from "../ui/Notice";

const columns = [{ accessorKey: "path" }];

export function useCatalogTable(
  items: CatalogItem[],
  selection: CatalogItem[],
  setSelection: (items: CatalogItem[]) => void,
  setNotice: (notice: ActionFeedback | undefined) => void,
) {
  const rowSelection = useMemo(
    () => Object.fromEntries(selection.map((item) => [item.id, true] as const)),
    [selection],
  );
  return useTable({
    features: catalogFeatures,
    data: items,
    columns,
    getRowId: (item) => item.id,
    manualPagination: true,
    state: { rowSelection },
    onRowSelectionChange: (update) => {
      const next = functionalUpdate(update, rowSelection);
      const result = selectedRevisions(selection, items, next);
      if (result.length > 100) {
        setNotice({ ok: false, text: "一次最多选择 100 项，请先取消部分选择。" });
        return;
      }
      setSelection(result);
      setNotice(undefined);
    },
  });
}
