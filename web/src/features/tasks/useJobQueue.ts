import { getResponse, postJson } from "../../api/management";
import { useQueries, useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import type { Kind, Snapshot, Change } from "./queue";
import { bucket, mergeJobs } from "./queue";
import { failureSummary } from "./failures/model";

const queryKey = ["background-jobs"];

async function read(change?: Change, signal?: AbortSignal, suffix = ""): Promise<Snapshot> {
  const response = change
    ? await postJson("/manage/background" + suffix, change)
    : await getResponse("/manage/background" + suffix, { cache: "no-store", signal });
  if (!response.ok) throw new Error("任务状态不可用");
  return response.json();
}

export function useJobQueue() {
  const cache = useQueryClient();
  const [kind, setKind] = useState<Kind>("subtitle");
  const [selected, setSelected] = useState<string[]>([]);
  const [reason, setReason] = useState("");
  function filterFailures(next: string) {
    setSelected([]);
    setReason(next);
  }

  const [pages, setPages] = useState<{ group: string; offset: number }[]>([]);
  const extra = useQueries({
    queries: pages.map(({ group, offset }) => ({
      queryKey: [...queryKey, kind, group, offset],
      queryFn: ({ signal }) =>
        read(undefined, signal, "?kind=" + kind + "&bucket=" + group + "&offset=" + offset),
      refetchInterval: 5000,
    })),
  });
  const query = useQuery({
    queryKey: [...queryKey, kind],
    queryFn: ({ signal }) => read(undefined, signal, "?kind=" + kind),
    refetchInterval: 5000,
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
  const rows =
    query.data && mergeJobs(kind, [query.data.recent, ...extra.map((q) => q.data?.recent ?? [])]);
  const failures = failureSummary(rows ?? [], reason);
  const visible = failures.matches ?? rows ?? [];
  const selectable = visible.flatMap((row) =>
    row.control && bucket(row.status) !== "done" ? [row.control] : [],
  );
  const busy = mutation.isPending || query.isError;
  const chosen = visible.filter((row) => row.control && selected.includes(row.control));
  const current = chosen.length > 0 && chosen.length === selected.length;
  const eligible = (statuses: readonly string[]) =>
    !busy && current && chosen.every((row) => statuses.includes(row.status));
  return {
    kind,
    setKind,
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
    failures,
    filterFailures,
    selectable,
    busy,
    current,
    eligible,
  };
}
