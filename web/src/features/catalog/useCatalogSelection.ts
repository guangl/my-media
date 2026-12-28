import type { ActionFeedback } from "../ui/Notice";
import { useEffect, useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { api } from "../../api/client";
import type { CatalogItem } from "../../gen/mymedia/v1/system_pb";
import { canRefresh, changeCatalogItems } from "./catalogChanges";
import type { ChangeOptions } from "./catalogChanges";
import { errorText } from "./errorText";
import type { useLibraryCatalog } from "./useLibraryCatalog";

export type CatalogPosition = (
  library: string,
  work?: string,
  season?: string,
  item?: string,
) => void;

export function useCatalogSelection(
  libraryId: string,
  initial: CatalogItem | undefined,
  catalog: ReturnType<typeof useLibraryCatalog>,
  locateTarget: (id?: string) => void,
) {
  const { data, options } = catalog;
  const [opened, open] = useState(!!initial);
  function locate(item?: CatalogItem) {
    if (item) client.setQueryData(["catalog-target", item.id], item);
    locateTarget(item?.id);
  }
  const [selection, setSelection] = useState<CatalogItem[]>(initial ? [initial] : []);
  const [notice, setNotice] = useState<ActionFeedback>();
  const [busy, setBusy] = useState(false);
  const client = useQueryClient();
  const item = opened && initial && initial.id === selection[0]?.id ? initial : selection[0];
  const changed =
    initial && initial.id === selection[0]?.id && initial.revision !== selection[0].revision;
  useEffect(() => {
    if (changed) void client.invalidateQueries({ queryKey: ["catalog", libraryId] });
  }, [changed, initial?.revision, client, libraryId]);
  const single = selection.length === 1;
  function reset() {
    setSelection([]);
    setNotice(undefined);
  }
  async function act(action: string, extra: ChangeOptions = {}) {
    setBusy(true);
    setNotice(undefined);
    try {
      const reload = canRefresh(action);
      const targets = reload && single && item ? [item] : selection;
      const result = await changeCatalogItems(api, libraryId, action, targets, extra);
      if (single && opened && item && (reload || action === "match")) {
        await client.invalidateQueries({ queryKey: ["catalog-target", item.id] });
        void data.refetch();
        return;
      }
      setNotice({
        ok: true,
        text:
          action === "recheck"
            ? "已安排重新读取文件信息。"
            : action === "refresh"
              ? "已安排刷新 " + result.affected + " 项资料。"
              : "已更新 " + result.affected + " 条记录。",
      });
      setSelection([]);
      open(false);
      locate();
      await Promise.all([data.refetch(), options.refetch()]);
    } catch (e) {
      setNotice({ ok: false, text: errorText(e) });
    } finally {
      setBusy(false);
    }
  }

  return {
    opened,
    open,
    locate,
    selection,
    setSelection,
    notice,
    setNotice,
    busy,
    reset,
    act,
    item,
    changed,
  };
}
