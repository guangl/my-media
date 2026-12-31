export type Book = {
  id: string;
  title: string;
  url: string;
  enabled: boolean;
  finished: boolean;
  checking: boolean;
  checked: number;
  next: number;
  error: string;
  revision: number;
  count: number;
  latest: string;
};

export type Edition = { title: string; chapters: { title: string; body: string }[] };

export function status(book: Book) {
  if (book.finished) return "已完结";
  if (!book.enabled) return "已暂停";
  if (book.checking) return "同步中";
  if (book.error) return "待重试";
  if (!book.checked) return "等待同步";
  return "追更中";
}

export function exportText(book: Edition) {
  const name = book.title.replace(/[\\/:*?"<>|]/g, "_").slice(0, 80);
  return {
    name: name + ".txt",
    text:
      "\uFEFF" +
      [book.title, ...book.chapters.map((c) => c.title + "\n\n" + c.body.trim())].join("\n\n") +
      "\n",
  };
}
