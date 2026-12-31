import { create } from "@bufbuild/protobuf";
import { InfiniteQueryObserver, QueryClient } from "@tanstack/react-query";
import { afterEach, expect, test, vi } from "vitest";
import { api } from "../../../../src/api/client";
import { historyQuery } from "../../../../src/features/viewing/history/query";
import { WatchStateResponseSchema } from "../../../../src/gen/mymedia/v1/system_pb";

vi.mock("../../../../src/api/client", () => ({ api: { watchState: vi.fn() } }));
const range = { historyFrom: 100, historyUntil: 200 };

afterEach(() => vi.resetAllMocks());

test("each history page keeps the same time bounds and stops on a repeated cursor", async () => {
  const request = vi.mocked(api.watchState);
  request.mockResolvedValue(create(WatchStateResponseSchema, { next: "next" }));
  const client = new QueryClient();
  const observer = new InfiniteQueryObserver(client, historyQuery(range));
  expect((await observer.refetch()).data?.pages[0].next).toBe("next");
  expect((await observer.fetchNextPage()).hasNextPage).toBe(false);
  expect(request.mock.calls.map(([args]) => args)).toEqual([
    { action: "history", ...range, after: "" },
    { action: "history", ...range, after: "next" },
  ]);
  client.clear();
});

test("changing dates cancels the old read and releases personal history when the panel closes", async () => {
  const request = vi.mocked(api.watchState);
  request.mockImplementation(() => new Promise(() => {}));
  const client = new QueryClient();
  const observer = new InfiniteQueryObserver(client, historyQuery(range));
  const unsubscribe = observer.subscribe(() => {});
  observer.setOptions(historyQuery({ ...range, historyFrom: 123 }));
  expect(request.mock.calls.map(([, options]) => options?.signal?.aborted)).toEqual([true, false]);
  unsubscribe();
  expect(request.mock.calls[1][1]?.signal?.aborted).toBe(true);
  await vi.waitFor(() => expect(client.getQueryCache().getAll()).toHaveLength(0));
});
