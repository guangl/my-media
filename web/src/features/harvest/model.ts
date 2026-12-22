import type { CatalogItem } from "../../gen/mymedia/v1/system_pb";

export type Kind = "movie" | "series" | "av";
export type Target = { id: string; revision: string };
export type Work = {
  kind: Kind;
  query: string;
  year?: number;
  provider?: string;
  external?: string;
  targets?: Target[];
  source_files?: string[];
};
export type Hit = {
  id: string;
  provider: string;
  title: string;
  year?: number;
  original_languages: string[];
  cover_url?: string;
};
export type Job = {
  id: string;
  batch: string;
  status: string;
  created: string;
  applied?: string;
  output?: string;
  note: string;
  request: Work;
  candidates: Hit[];
  title?: string;
  total: number;
  failures: number;
};
export type Snapshot = {
  localized_sources?: Record<string, Record<string, string>>;
  fields: Record<string, unknown>;
  field_sources: Record<string, string>;
  localized_metadata: Record<string, Record<string, string>>;
  sources: { provider: string; url: string; note?: string; status: string }[];
};
export const kinds = { movie: "电影", series: "剧集", av: "番号" };
export const states: Record<string, string> = {
  queued: "排队中",
  running: "采集中",
  review: "未匹配",
  done: "已完成",
  failed: "失败",
  paused: "已暂停",
  cancelled: "已取消",
};
export function lines(value: string, kind: Kind): Work[] {
  return value
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter(Boolean)
    .map((line) => {
      const tag =
        /^(电影|剧集|AV|mywife|(?:有码|无码|素人|FC2|欧美|国产|动漫里番)?番号)\s*[:：]\s*/i.exec(
          line,
        );
      const query = line.slice(tag?.[0].length ?? 0).trim();
      return {
        kind: !tag ? kind : tag[1] === "电影" ? "movie" : tag[1] === "剧集" ? "series" : "av",
        query,
      };
    });
}
export type Entry = Pick<
  CatalogItem,
  "id" | "revision" | "path" | "series" | "season" | "provider" | "externalId"
> & { title?: string; year?: string; kind?: Kind };
export function selected(items: Entry[], fallback: Kind): Work[] {
  const works = new Map<string, Work>();
  for (const row of items) {
    const query =
      fallback === "av"
        ? row.externalId ||
          row.path
            .split("/")
            .at(-1)
            ?.replace(/\.[^.]+$/, "") ||
          row.title ||
          ""
        : row.series || row.title || row.path;
    const kind = fallback === "av" ? "av" : (row.kind ?? fallback);
    const year = row.year && /^\d{4}$/.test(row.year) ? Number(row.year) : undefined;
    const external = kind !== "av" && row.provider !== "local" ? row.externalId : "";
    const provider = external ? row.provider : undefined;
    const key = JSON.stringify([query, year, kind, provider, external, row.season]);
    const work = works.get(key) ?? {
      query,
      kind,
      provider,
      year,
      external,
      targets: [],
      source_files: [],
    };
    work.targets?.push({ id: row.id, revision: row.revision });
    work.source_files?.push(row.path.split("/").at(-1) ?? row.path);
    works.set(key, work);
  }
  return [...works.values()];
}
export async function request(library: string, action: string, args: object = {}) {
  const response = await fetch("/manage/harvest", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ ...args, library, action }),
  });
  if (!response.ok) throw new Error((await response.text()) || "采集服务不可用");
  return response;
}
export async function call<T>(library: string, action: string, args: object = {}): Promise<T> {
  return (await request(library, action, args)).json();
}
