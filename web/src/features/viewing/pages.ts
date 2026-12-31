export const pages = [
  { value: "progress", label: "进度" },
  { value: "history", label: "记录" },
  { value: "bookmarks", label: "书签" },
  { value: "favorites", label: "收藏" },
  { value: "playlists", label: "片单" },
] as const;

export type ViewingPage = (typeof pages)[number]["value"];

export function viewingSearch(input: Record<string, unknown>): { page?: ViewingPage } {
  const page = pages.find(({ value }) => value === input.page)?.value;
  return page && page !== "progress" ? { page } : {};
}
