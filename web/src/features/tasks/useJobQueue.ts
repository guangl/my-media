import { getResponse, postJson } from "../../api/management";
import { useQueries, useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import type { Kind, Snapshot, Change } from "./queue";
import { bucket, mergeJobs } from "./queue";
import type { Focus, Page, Target } from "./focus/model";
import { activePages, focusQueue, selectionCurrent } from "./focus/model";

const queryKey = ["background-jobs"];

async function read(change?: Change, signal?: AbortSignal, suffix = ""): Promise<Snapshot> {
  const response = change
    ? await postJson("/manage/background" + suffix, change)
    : await getResponse("/manage/background" + suffix, { cache: "no-store", signal });
  if (!response.ok) throw new Error("任务状态不可用");
  return response.json();
}

export function useJobQueue(kind: Kind, focus: Focus) {
  const cache = useQueryClient();
  const [selected, setSelected] = useState<Target[]>([]);
  const [reason, setReason] = useState("");
  function filterFailures(next: string) {
    setSelected([]);
    setReason(next);
  }
  const [requested, setPages] = useState<Page[]>([]);
  const query = useQuery({
    queryKey: [...queryKey, kind],
    queryFn: ({ signal }) => read(undefined, signal, "?kind=" + kind),
    refetchInterval: 5000,
    staleTime: 0,
    gcTime: 0,
  });
  const recent = query.data?.recent.filter((row) => row.kind === kind) ?? [];
  const pages = activePages(recent, requested);
  const extra = useQueries({
    queries: pages.map(({ group, offset }) => ({
      queryKey: [...queryKey, kind, group, offset],
      queryFn: ({ signal }) =>
        read(undefined, signal, "?kind=" + kind + "&bucket=" + group + "&offset=" + offset),
      refetchInterval: 5000,
      staleTime: 0,
      gcTime: 0,
    })),
  });
  const mutation = useMutation({
    mutationFn: (next: Change) => read(next),
    onMutate: () => cache.cancelQueries({ queryKey }),
    onSuccess: (data) => {
      setSelected([]);
      setPages([]);
      cache.setQueryData<Snapshot>(
        [...queryKey, kind],
        (old) =>
          old && {
            ...old,
            limits: data.limits,
            windows: data.windows,
          },
      );
    },
    onSettled: () => cache.invalidateQueries({ queryKey }),
  });
  const limit = query.data?.limits.find((row) => row.kind === kind);
  const plan = query.data?.windows?.find((w) => w.kind === kind);
  const rows = mergeJobs(kind, [
    recent,
    ...extra.map(
      (q, i) => q.data?.recent.filter((row) => bucket(row.status) === pages[i].group) ?? [],
    ),
  ]);
  const { options, sections, selectable, failed, failures } = focusQueue(rows, focus, reason);
  const busy = mutation.isPending || query.isError || query.isPaused;
  const controlBusy =
    busy ||
    extra.some(
      (q, i) => (focus === "all" || pages[i].group === focus) && (q.isError || q.isPaused),
    );
  const current = selectionCurrent(selectable, selected);
  return {
    kind,
    focus,
    options,
    failures,
    filterFailures,
    selected,
    setSelected,
    pages,
    setPages,
    extra,
    query,
    mutation,
    limit,
    plan,
    rows,
    sections,
    selectable,
    failed,
    busy,
    controlBusy,
    current,
  };
}
