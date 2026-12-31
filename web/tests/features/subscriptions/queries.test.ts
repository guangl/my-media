import { QueryClient, QueryObserver } from "@tanstack/react-query";
import { afterEach, expect, test, vi } from "vitest";
import { subscriptionOptions } from "../../../src/features/subscriptions/queries";

vi.hoisted(() => vi.stubGlobal("location", { origin: "http://127.0.0.1" }));
afterEach(() => vi.unstubAllGlobals());

test("closes the compact snapshot request when its last observer leaves", async () => {
  const fetch = vi.fn().mockImplementation(() => new Promise(() => {}));
  vi.stubGlobal("fetch", fetch);
  const client = new QueryClient();
  const closeOverview = new QueryObserver(client, subscriptionOptions).subscribe(() => {});
  const closeList = new QueryObserver(client, subscriptionOptions).subscribe(() => {});
  expect(fetch).toHaveBeenCalledTimes(1);
  const [path, request] = fetch.mock.calls[0];
  expect(path).toBe("/api/subscriptions/state");
  expect(JSON.parse(request.body)).toEqual({ compact: true });
  closeOverview();
  expect(request.signal.aborted).toBe(false);
  closeList();
  expect(request.signal.aborted).toBe(true);
  await vi.waitFor(() => expect(client.getQueryCache().getAll()).toHaveLength(0));
});
