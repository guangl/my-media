import { equals } from "@bufbuild/protobuf";
import { TaskSchema } from "../../gen/mymedia/v1/system_pb";
import type { Task } from "../../gen/mymedia/v1/system_pb";

function timestamp(value: string) {
  // PostgreSQL can omit offset minutes. Parse whole seconds so Date never rounds microseconds.
  const iso = value.replace(" ", "T").replace(/([+-]\d{2})$/, "$1:00");
  const fraction = iso.match(/\.(\d+)/)?.[1] ?? "";
  return {
    seconds: Date.parse(iso.replace(/\.\d+/, "")) / 1000,
    micros: Number(fraction.padEnd(6, "0")),
  };
}

function compareUpdated(left: string, right: string) {
  if (left === right) return 0;
  const a = timestamp(left);
  const b = timestamp(right);
  return a.seconds - b.seconds || a.micros - b.micros;
}

const terminal = new Set(["completed", "cancelled", "failed"]);

export function mergeSnapshot(previous: Task[] | undefined, next: Task[]) {
  const old = new Map(previous?.map((t) => [t.id, t]));
  const rows = next.map((t) => {
    const before = old.get(t.id);
    if (!before) return t;
    const order = compareUpdated(before.updated, t.updated);
    if (order > 0) return before;
    if (order === 0 && terminal.has(before.status) && !terminal.has(t.status)) return before;
    // Library fields and deduplicated scan priority can change independently of scan.updated.
    return order === 0 && equals(TaskSchema, before, t) ? before : t;
  });
  if (previous && previous.length === rows.length && rows.every((row, i) => row === previous[i])) {
    return previous;
  }
  return rows;
}

// The current filter or selection may change before a batch request completes.
export function updateSelection(current: string[], ids: string[], checked: boolean) {
  const next = new Set(current);
  for (const id of ids) {
    if (checked) next.add(id);
    else next.delete(id);
  }
  return [...next];
}
