import type { Task } from "../../gen/mymedia/v1/system_pb";
function millis(value: string) {
  // PostgreSQL emits a space and can omit the minutes in its UTC offset.
  return Date.parse(value.replace(" ", "T").replace(/([+-]\d{2})$/, "$1:00"));
}
export function mergeSnapshot(previous: Task[] | undefined, next: Task[]) {
  const old = new Map(previous?.map((t) => [t.id, t]));
  return next.map((t) => {
    const before = old.get(t.id);
    // Keep microsecond precision when the database sends multiple updates per millisecond.
    if (!before) return t;
    const delta = millis(before.updated) - millis(t.updated);
    return delta > 0 ||
      (delta === 0 &&
        (before.updated > t.updated ||
          (before.updated === t.updated && before.priority === t.priority)))
      ? before
      : t;
  });
}
