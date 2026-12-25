import { useEffect, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { api } from "../../api/client";
import type { CatalogItem } from "../../gen/mymedia/v1/system_pb";
import { errorText } from "./errorText";

export function useLibraryScan(
  libraryId: string,
  setSelection: (items: CatalogItem[]) => void,
  setNotice: (message: string) => void,
) {
  const client = useQueryClient();
  const [scanId, setScanId] = useState("");
  const [scanTip, setScanTip] = useState(false);
  useEffect(() => {
    if (!scanTip) return;
    const timer = window.setTimeout(() => setScanTip(false), 3000);
    return () => window.clearTimeout(timer);
  }, [scanTip, scanId]);
  const scan = useQuery({
    queryKey: ["catalogScan", libraryId, scanId],
    enabled: !!scanId,
    refetchInterval: 2000,
    queryFn: async ({ signal }) =>
      (await api.listTasks({ id: scanId }, { signal })).tasks[0] ?? null,
  });
  useEffect(() => {
    if (
      !scanId ||
      scan.data === undefined ||
      (scan.data && ["running", "queued", "paused"].includes(scan.data.status))
    )
      return;
    setScanId("");
    void client.invalidateQueries({ queryKey: ["catalog", libraryId] });
    void client.invalidateQueries({ queryKey: ["catalogFilters", libraryId] });
    if (scan.data?.status === "completed") {
      setSelection([]);
    } else if (scan.data?.reason) {
      setScanTip(false);
      setNotice(scan.data.reason);
    }
  }, [scan.data, scanId, libraryId, client, setSelection, setNotice]);
  async function rescan() {
    try {
      const task = await api.manageTask({
        action: "scan",
        id: libraryId,
      });
      setScanId(task.id);
      setNotice("");
      setScanTip(true);
    } catch (e) {
      setScanTip(false);
      setNotice(errorText(e));
    }
  }
  return { scanTip, rescan };
}
