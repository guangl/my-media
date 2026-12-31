import { localMediaPath, readProgress, writeProgress } from "../../api/localMedia";
import type { MediaIdentity, Progress } from "../../api/localMedia";
import { rememberUnit, storedUnit } from "./player";
import type { LocalPlayerProps } from "./player";

export type Checkpoint = {
  index?: number;
  progress?: Progress;
  pending?: boolean;
  unconfirmed?: Progress;
  offline?: boolean;
};

export type SyncStatus = "online" | "offline" | "conflict";

// A quick close/reopen (including queue navigation) must see the final PUT.
const requests = new Map<string, Promise<void>>();
function serial<T>(item: MediaIdentity, work: () => Promise<T>): Promise<T> {
  const key = localMediaPath(item);
  const previous = requests.get(key);
  const task = previous ? previous.then(work) : work();
  const done = task.then(
    () => {},
    () => {},
  );
  requests.set(key, done);
  void done.then(() => {
    if (requests.get(key) === done) requests.delete(key);
  });
  return task;
}

function samePosition(a: Progress, b: Progress) {
  return a.index === b.index && a.positionMs === b.positionMs && a.fraction === b.fraction;
}

function acknowledged(request: Progress, saved: Progress) {
  return request.version + 1 === saved.version && samePosition(request, saved);
}

export function checkpoint(item: MediaIdentity, total: number): Promise<Checkpoint> {
  return serial(item, async () => {
    const local = storedUnit(item, total);
    try {
      const current = await readProgress(item);
      if (current.index >= total) throw new Error("进度超出目录范围");
      // Unsynced edits remain resumable until another device advances the version.
      if (local?.pending && local.progress) {
        if (local.progress.version === current.version) return local;
        if (
          local.unconfirmed &&
          acknowledged(local.unconfirmed, current) &&
          !samePosition(local.progress, current)
        ) {
          const progress = { ...local.progress, version: current.version };
          rememberUnit(item, progress.index, progress, true);
          return { index: progress.index, progress, pending: true };
        }
      }
      if (!current.version) {
        if (!local?.progress) return local ?? {};
        // A fresh server only accepts the initial version. Keep the browser position.
        return { index: local.index, progress: { ...local.progress, version: 0 }, pending: true };
      }
      rememberUnit(item, current.index, current);
      return { index: current.index, progress: current };
    } catch {
      return { ...local, offline: true };
    }
  });
}

export function progressSession(
  item: MediaIdentity,
  initial: Checkpoint,
  notify: (status: SyncStatus) => void,
) {
  let version = initial.progress?.version ?? 0;
  let current = initial.progress;
  let unconfirmed = initial.unconfirmed;
  let dirty = initial.pending === true;
  let stopped = false;
  let timer: number | undefined;

  function stop(latest: Progress) {
    stopped = true;
    clearTimeout(timer);
    rememberUnit(item, latest.index, latest);
    notify("conflict");
  }

  function cache(pending: boolean) {
    if (current) rememberUnit(item, current.index, { ...current, version }, pending, unconfirmed);
  }

  async function commit(value: Progress) {
    // Keep the exact unacknowledged request separate from newer local movement.
    // Retry it first so only a proven lost response can advance a stale version.
    const retry = unconfirmed;
    unconfirmed = { ...value, version };
    cache(true);
    const result = await writeProgress(item, unconfirmed);
    if (result.conflict && (!retry || !acknowledged(retry, result.current))) {
      stop(result.current);
      return;
    }
    version = result.current.version;
    unconfirmed = undefined;
    cache(!!current && !samePosition(current, result.current));
  }

  function flush() {
    clearTimeout(timer);
    timer = undefined;
    if (stopped || !dirty || !current) return;
    dirty = false;
    const value = current;
    return serial(item, async () => {
      if (stopped) return;
      try {
        const retry = unconfirmed;
        if (retry) await commit(retry);
        if (!stopped && (!retry || !samePosition(retry, value))) await commit(value);
        if (!stopped) notify("online");
      } catch {
        if (current === value) dirty = true;
        notify("offline");
      }
    });
  }

  const report: LocalPlayerProps["report"] = (
    { index, positionMs = 0, fraction = 0 },
    immediate,
  ) => {
    if (stopped) return;
    if (
      current?.index !== index ||
      current.positionMs !== positionMs ||
      Math.abs(current.fraction - fraction) > 1e-9
    ) {
      current = { version, index, positionMs, fraction };
      dirty = true;
      cache(true);
    }
    if (immediate) void flush();
    else if (dirty && timer === undefined) timer = window.setTimeout(flush, 2000);
  };

  function refresh() {
    if (stopped) return;
    if (dirty) return flush();
    return serial(item, async () => {
      if (stopped || unconfirmed) return;
      try {
        const latest = await readProgress(item);
        if (latest.version !== version) stop(latest);
        else notify("online");
      } catch {
        notify("offline");
      }
    });
  }

  return { report, flush, refresh };
}
