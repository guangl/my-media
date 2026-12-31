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

test("stops live polling while paused without replacing the active query", () => {
  const url = "/manage/events?q=scan&before=0";
  const live = eventQuery(url, 0, false, 1);
  const paused = eventQuery(url, 0, true, 1);
  expect(paused.refetchInterval).toBe(false);
  expect(paused.queryKey).toEqual(live.queryKey);
  expect(eventQuery(url, 0, false, 24).queryKey).not.toEqual(live.queryKey);
});

test("each poll advances both bounds and returns the exact window for that page", async () => {
  const urls: string[] = [];
  const now = vi.spyOn(Date, "now").mockReturnValue(Date.UTC(2027, 0, 1));
  const client = new QueryClient();
  vi.stubGlobal("fetch", (url: string) => {
    urls.push(url);
    return Response.json({ days: 1, mib: 1, events: [] });
  });
  try {
    const url = "/manage/events?q=running&category=scan&level=info&before=0";
    const query = eventQuery(url, 0, false, 1);
    const first = await client.fetchQuery(query);
    now.mockReturnValue(Date.UTC(2027, 0, 1, 0, 0, 3));
    const next = await client.fetchQuery(query);
    expect(urls).toEqual([url + first.bounds, url + next.bounds]);
    expect(new URLSearchParams(first.bounds).get("from")).toBe("2026-12-31T23:00:00.000Z");
    expect(new URLSearchParams(next.bounds).get("until")).toBe("2027-01-01T00:00:03.000Z");
    expect(client.getQueryCache().getAll()).toHaveLength(1);
  } finally {
    client.clear();
    now.mockRestore();
  }
});
