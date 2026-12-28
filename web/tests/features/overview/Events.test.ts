import { QueryClient, QueryObserver } from "@tanstack/react-query";
import { afterEach, expect, test, vi } from "vitest";
import { eventQuery } from "../../../src/features/overview/Events";

afterEach(() => vi.unstubAllGlobals());

test("only the latest log page polls", () => {
  expect(eventQuery("/manage/events?before=0", 0).refetchInterval).toBe(3000);
  const history = eventQuery("/manage/events?before=42", 42);
  expect(history.refetchInterval).toBe(false);
  expect(history.refetchOnWindowFocus).toBe(false);
  expect(history.refetchOnReconnect).toBe(false);
});

test("changing the log filter and closing the panel cancel reads and release cached pages", async () => {
  const signals: AbortSignal[] = [];
  vi.stubGlobal("fetch", (_: string, { signal }: RequestInit) => {
    signals.push(signal!);
    return new Promise(() => {});
  });
  const client = new QueryClient();
  const observer = new QueryObserver(client, eventQuery("/manage/events?q=a", 0));
  const close = observer.subscribe(() => {});
  observer.setOptions(eventQuery("/manage/events?q=ab", 0));
  expect(signals.map((s) => s.aborted)).toEqual([true, false]);
  close();
  expect(signals[1].aborted).toBe(true);
  await vi.waitFor(() => expect(client.getQueryCache().getAll()).toHaveLength(0));
});
