import type { Playlist } from "../../../gen/mymedia/v1/system_pb";

export const maxItems = 5000;
const utf8 = new TextEncoder();

export function playlistErrors(list: Playlist) {
  const errors: { title?: string; summary?: string; items?: string } = {};
  if (!list.title.trim()) errors.title = "请填写片单名称";
  else if (list.title.includes("\0") || utf8.encode(list.title).length > 300)
    errors.title = "名称不能包含空字符，最多 300 字节（约 100 个汉字）";
  if (list.summary.includes("\0") || utf8.encode(list.summary).length > 6000)
    errors.summary = "简介不能包含空字符，最多 6000 字节（约 2000 个汉字）";
  if (list.items.length > maxItems) errors.items = "每个片单最多可添加 5000 个视频";
  else if (list.coverId && !list.items.includes(list.coverId))
    errors.items = "请重新指定封面或跟随第一项";
  return errors;
}

export function copyPlaylist(list: Playlist, id: string): Playlist {
  return { ...list, id, revision: 0, currentId: "" };
}

// Work on the complete ID sequence. Catalog results may omit unavailable videos.
export function appendVideo(list: Playlist, id: string): Playlist {
  if (list.items.includes(id) || list.items.length >= maxItems) return list;
  return { ...list, items: [...list.items, id] };
}

export function removeVideo(list: Playlist, id: string): Playlist {
  return {
    ...list,
    items: list.items.filter((item) => item !== id),
    coverId: list.coverId === id ? "" : list.coverId,
    currentId: list.currentId === id ? "" : list.currentId,
  };
}

export function moveVideo(list: Playlist, from: number, to: number): Playlist {
  if (!list.items[from] || !list.items[to] || from === to) return list;
  const items = list.items.slice();
  items.splice(to, 0, ...items.splice(from, 1));
  return { ...list, items };
}

export function pageOffset(index: number, count: number, size: number) {
  return Math.floor(Math.max(0, Math.min(index, count - 1)) / size) * size;
}
