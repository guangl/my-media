import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { Progress } from "../../../src/api/localMedia";
import { lastUnit, rememberUnit, storedUnit } from "../../../src/features/localMedia/player";
import { checkpoint, progressSession } from "../../../src/features/localMedia/progress";

const item = { id: "file", revision: "7" };
const zero = { index: 0, version: 0, positionMs: 0, fraction: 0 };

beforeEach(() => {
  vi.useFakeTimers();
  vi.stubGlobal("window", { setTimeout });
  const store = new Map<string, string>();
  vi.stubGlobal("localStorage", {
    getItem: (key: string) => store.get(key) ?? null,
    setItem: store.set.bind(store),
  });
});
afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

test("uses an old local bookmark when the server has no progress and imports the next device's update", async () => {
  rememberUnit(item, 2);
  const shared = { ...zero, index: 1, version: 2, positionMs: 1245 };
  const send = vi
    .fn()
    .mockResolvedValueOnce(Response.json(zero))
    .mockResolvedValueOnce(Response.json(shared))
    .mockRejectedValueOnce(new Error());
  vi.stubGlobal("fetch", send);
  expect((await checkpoint(item, 4)).index).toBe(2);
  expect((await checkpoint(item, 4)).progress).toEqual(shared);
  expect(await checkpoint(item, 4)).toMatchObject({ progress: shared, offline: true });
  expect(lastUnit(item, 4)).toBe(1);
  expect(lastUnit({ ...item, revision: "8" }, 4)).toBeUndefined();
});

test("many changes coalesce and a final write precedes an immediately reopened viewer", async () => {
  let latest = zero;
  let finish!: () => void;
  const writes: Progress[] = [];
  const send = vi.fn(async (_url: string, options: RequestInit) => {
    if (options.method === "PUT") {
      const value = JSON.parse(String(options.body)) as Progress;
      writes.push(value);
      expect(value.version).toBe(latest.version);
      if (!value.version)
        await new Promise<void>((resolve) => {
          finish = resolve;
        });
      latest = { ...value, version: value.version + 1 };
    }
    return Response.json(latest);
  });
  vi.stubGlobal("fetch", send);
  const sync = progressSession(item, {}, vi.fn());
  sync.report({ index: 0 });
  sync.report({ index: 1 });
  sync.report({ index: 2 });
  expect(lastUnit(item, 4)).toBe(2);
  expect(send).not.toHaveBeenCalled();
  await vi.advanceTimersByTimeAsync(2000);
  expect(writes).toEqual([{ ...zero, index: 2 }]);
  sync.report({ index: 3 });
  void sync.flush();
  const reopened = checkpoint(item, 4);
  expect(send).toHaveBeenCalledTimes(1);
  finish();
  expect((await reopened).progress).toEqual({ ...zero, index: 3, version: 2 });
  expect(writes[1]).toEqual({ ...zero, index: 3, version: 1 });
  expect(storedUnit(item, 4)?.pending).toBe(false);
  sync.report({ index: 3 }, true);
  expect(send).toHaveBeenCalledTimes(3);
});

test("a conflicting writer wins over queued saves, including later cleanup and refocus", async () => {
  const shared = { ...zero, index: 2, version: 3, fraction: 0.375 };
  const send = vi.fn().mockResolvedValue(Response.json(shared, { status: 409 }));
  vi.stubGlobal("fetch", send);
  const notify = vi.fn();
  const sync = progressSession(item, { progress: { ...zero, version: 2 } }, notify);
  sync.report({ index: 0, fraction: 0.5 }, true);
  sync.report({ index: 1, fraction: 0.2 });
  await sync.flush();
  sync.report({ index: 3 }, true);
  await sync.refresh();
  expect(send).toHaveBeenCalledTimes(1);
  expect(notify).toHaveBeenCalledWith("conflict");
  expect(storedUnit(item, 4)).toMatchObject({ progress: shared, pending: false });
});

test("retry an offline edit against only its original version and stop on a newer device", async () => {
  const old = { ...zero, version: 4, index: 1 };
  const current = { ...old, positionMs: 1762 };
  const shared = { ...zero, version: 6, index: 3 };
  const send = vi
    .fn()
    .mockResolvedValueOnce(new Response(null, { status: 503 }))
    .mockResolvedValueOnce(Response.json(old))
    .mockResolvedValueOnce(Response.json({ ...current, version: 5 }))
    .mockResolvedValueOnce(Response.json(shared));
  vi.stubGlobal("fetch", send);
  const notify = vi.fn();
  const sync = progressSession(item, { progress: old }, notify);
  sync.report(current);
  await sync.flush();
  expect(notify).toHaveBeenCalledWith("offline");
  expect(await checkpoint(item, 4)).toMatchObject({ pending: true, progress: current });
  await sync.refresh();
  expect(JSON.parse(send.mock.calls[2][1].body)).toEqual(current);
  expect(storedUnit(item, 4)?.pending).toBe(false);
  await sync.refresh();
  sync.report({ index: 2 }, true);
  expect(send).toHaveBeenCalledTimes(4);
  expect(notify).toHaveBeenLastCalledWith("conflict");
  expect(lastUnit(item, 4)).toBe(3);
});

test("bad responses cannot replace the last valid position and storage is optional", async () => {
  const local = { ...zero, index: 2, version: 1 };
  rememberUnit(item, 2, local);
  const send = vi
    .fn()
    .mockResolvedValueOnce(Response.json({ ...zero, index: 8, version: 9 }))
    .mockResolvedValueOnce(Response.json({ ...zero, fraction: -1 }))
    .mockResolvedValueOnce(Response.json(local));
  vi.stubGlobal("fetch", send);
  for (let i = 0; i < 2; i++)
    expect(await checkpoint(item, 4)).toMatchObject({ offline: true, progress: local });
  vi.stubGlobal("localStorage", undefined);
  expect((await checkpoint(item, 4)).progress).toEqual(local);
});

test("a lost acknowledgement accepts an exact retry and continues with the new version", async () => {
  const value = { ...zero, index: 2, version: 1, fraction: 0.675 };
  const send = vi
    .fn()
    .mockRejectedValueOnce(new Error("connection reset"))
    .mockResolvedValueOnce(Response.json(value, { status: 409 }))
    .mockResolvedValueOnce(Response.json({ ...zero, index: 3, version: 2 }));
  vi.stubGlobal("fetch", send);
  const notify = vi.fn();
  const sync = progressSession(item, {}, notify);
  sync.report(value);
  await sync.flush();
  await sync.refresh();
  sync.report({ index: 3 });
  await sync.flush();
  expect(JSON.parse(send.mock.calls[2][1].body)).toEqual({ ...zero, index: 3, version: 1 });
  expect(notify).not.toHaveBeenCalledWith("conflict");
  expect(lastUnit(item, 4)).toBe(3);
});

test("server reset preserves a valid browser position while restarting its version", async () => {
  const local = { ...zero, version: 5, index: 3 };
  rememberUnit(item, 3, local);
  const send = vi
    .fn()
    .mockResolvedValueOnce(Response.json(zero))
    .mockResolvedValueOnce(Response.json({ ...local, version: 1 }));
  vi.stubGlobal("fetch", send);
  const sync = progressSession(item, await checkpoint(item, 4), vi.fn());
  await sync.flush();
  expect(JSON.parse(send.mock.calls[1][1].body)).toEqual({ ...zero, index: 3 });
  expect(storedUnit(item, 4)?.progress?.version).toBe(1);
});

test("a subsequent page waits for the previous lost response to be acknowledged", async () => {
  const prior = { ...zero, index: 1 };
  const next = { ...zero, index: 2 };
  const send = vi
    .fn()
    .mockRejectedValueOnce(new Error("lost response"))
    .mockResolvedValueOnce(Response.json({ ...prior, version: 1 }, { status: 409 }))
    .mockResolvedValueOnce(Response.json({ ...next, version: 2 }));
  vi.stubGlobal("fetch", send);
  const sync = progressSession(item, {}, vi.fn());
  sync.report(prior);
  await sync.flush();
  sync.report(next);
  expect(storedUnit(item, 4)).toMatchObject({ progress: next, unconfirmed: prior });
  await sync.flush();
  expect(send.mock.calls.map(([, options]) => JSON.parse(options.body))).toEqual([
    prior,
    prior,
    { ...next, version: 1 },
  ]);
  expect(storedUnit(item, 4)).toMatchObject({ pending: false, progress: { ...next, version: 2 } });
});

test("reopening recovers a newer pending edit only if the prior request was accepted", async () => {
  const prior = { ...zero, version: 2, index: 1 };
  const next = { ...zero, version: 2, index: 2 };
  rememberUnit(item, 2, next, true, prior);
  vi.stubGlobal("fetch", vi.fn().mockResolvedValueOnce(Response.json({ ...prior, version: 3 })));
  expect(await checkpoint(item, 4)).toMatchObject({
    index: 2,
    progress: { ...next, version: 3 },
    pending: true,
  });
  rememberUnit(item, 2, next, true, prior);
  const other = { ...prior, version: 3, index: 3 };
  vi.stubGlobal("fetch", vi.fn().mockResolvedValueOnce(Response.json(other)));
  expect(await checkpoint(item, 4)).toMatchObject({ index: 3, progress: other });
  expect(storedUnit(item, 4)?.pending).toBe(false);
});
