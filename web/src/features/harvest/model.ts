import { postJson } from "../../api/management";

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
export function previewLibrary(
  library: string,
  kind: Kind,
  filter: { missing: string } | { targets: Target[] },
) {
  return call<{ works: Work[]; count: number }>(library, "previewLibrary", {
    kind,
    ...("targets" in filter
      ? { targets: filter.targets.map(({ id, revision }) => ({ id, revision })) }
      : filter),
  });
}

export async function request(library: string, action: string, args: object = {}) {
  const response = await postJson("/manage/harvest", { ...args, library, action });
  if (!response.ok) throw new Error((await response.text()) || "采集服务不可用");
  return response;
}
export async function call<T>(library: string, action: string, args: object = {}): Promise<T> {
  return (await request(library, action, args)).json();
}
