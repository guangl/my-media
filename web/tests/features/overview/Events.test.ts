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

test("pausing preserves the query key and disables live polling", () => {
  const url = "/manage/events?before=0";
  const paused = eventQuery(url, 0, true, 60);
  expect(paused.refetchInterval).toBe(false);
  expect(paused.queryKey).toEqual(eventQuery(url, 0, false, 60).queryKey);
  expect(paused.queryKey).not.toEqual(eventQuery(url, 0, false, 15).queryKey);
});

test("a live poll advances its bounds while the reading snapshot retains its own export range", async () => {
  const url = "/manage/events?category=scan&before=0";
  const now = vi.spyOn(Date, "now").mockReturnValue(Date.parse("2027-01-01T00:00:00Z"));
  const page = { days: 30, mib: 32, events: [] };
  const fetcher = vi.fn().mockImplementation(() => Response.json(page));
  vi.stubGlobal("fetch", fetcher);
  const client = new QueryClient();
  try {
    const options = eventQuery(url, 0, false, 15);
    const first = await client.fetchQuery(options);
    now.mockReturnValue(Date.parse("2027-01-01T00:00:03Z"));
    const second = await client.fetchQuery(options);
    expect(fetcher.mock.calls.map(([request]) => request)).toEqual([
      url + first.range,
      url + second.range,
    ]);
    expect(first.page).toEqual(page);
    expect(new URLSearchParams(first.range).get("from")).toBe("2026-12-31T23:45:00.000Z");
    expect(new URLSearchParams(second.range).get("from")).toBe("2026-12-31T23:45:03.000Z");
    expect(new URLSearchParams(first.range).get("until")).toBe("2027-01-01T00:00:00.000Z");
    expect(new URLSearchParams(second.range).get("until")).toBe("2027-01-01T00:00:03.000Z");
    expect(client.getQueryCache().getAll()).toHaveLength(1);
  } finally {
    now.mockRestore();
    client.clear();
  }
});
