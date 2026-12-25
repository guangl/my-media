import { useState } from "react";
import { Badge, Button, Checkbox, Group, TextInput } from "@mantine/core";
import type { CatalogItem, Library } from "../../gen/mymedia/v1/system_pb";
import { call, states } from "./model";
import { SnapshotView } from "./SnapshotView";
import type { Hit, Job, Snapshot } from "./model";
import type { HistoryActions } from "./actions";

type SearchResult = { candidates: Hit[]; notes: string[] };
export function useHarvestDetail(libraryId: string) {
  const [opened, setCurrent] = useState<Job>();
  const [record, setRecord] = useState<Snapshot>();
  const [term, setTerm] = useState("");
  const [hits, setHits] = useState<Hit[]>([]);
  const [replace, setReplace] = useState(false);
  async function open(job: Job) {
    setRecord(undefined);
    setCurrent(job);
    setHits(job.candidates);
    setTerm(job.request.query);

    setReplace(false);
    if (job.status === "done") setRecord(await call<Snapshot>(libraryId, "detail", { id: job.id }));
  }
  return { opened, setCurrent, record, term, setTerm, hits, setHits, replace, setReplace, open };
}
export function HarvestDetail({
  detail,
  current,
  lib,
  languages,
  selection,
  run,
  busy,
  setNotice,
  change,
  exportIds,
  correction,
  corrections,
  exports,
}: HistoryActions & {
  detail: ReturnType<typeof useHarvestDetail>;
  current: Job;
  lib: Library;
  languages: string[];
  selection: CatalogItem[];
  setNotice: (message: string) => void;
  correction: (provider: string, id: string) => Promise<void>;
}) {
  const { setCurrent, record, term, setTerm, hits, setHits, replace, setReplace } = detail;
  return (
    <>
      <Group justify="space-between">
        <Button variant="subtle" onClick={() => setCurrent(undefined)}>
          返回列表
        </Button>
        <Badge>{states[current.status]}</Badge>
      </Group>
      <h2>{current.title || current.request.query}</h2>
      <small>
        原查询 · {current.request.query} {current.request.year}{" "}
        {current.request.targets?.length ? " · " + current.request.targets.length + " 个文件" : ""}
      </small>
      {current.output && (
        <small>
          服务端导出 ·{" "}
          {current.output === "pending"
            ? "等待生成"
            : current.output === "failed"
              ? "自动导出失败，请手动下载"
              : current.output}
        </small>
      )}
      {current.note && <small>{current.note}</small>}
      {record && (
        <>
          <SnapshotView record={record} />
          {exports}
          <Button
            variant="light"
            disabled={busy}
            onClick={() => run(() => exportIds([current.id]))}
          >
            下载此作品
          </Button>
          {(!!current.request.targets?.length || !!selection.length) && (
            <Checkbox
              label="替换已有匹配和未锁定字段"
              checked={replace}
              onChange={(e) => setReplace(e.target.checked)}
            />
          )}
          {!!current.request.targets?.length && (
            <Button
              disabled={busy}
              onClick={() => run(() => change("apply", { id: current.id, replace }))}
            >
              写入原选条目 ({current.request.targets.length})
            </Button>
          )}
          {!!selection.length && (
            <Button
              disabled={busy}
              variant="light"
              onClick={() =>
                run(() =>
                  change("apply", {
                    id: current.id,
                    replace,
                    targets: selection.map(({ id, revision }) => ({ id, revision })),
                  }),
                )
              }
            >
              写入当前勾选的 {selection.length} 个文件
            </Button>
          )}
        </>
      )}
      {current.request.kind !== "av" && (
        <>
          <b>纠正匹配</b>
          <Group align="end">
            <TextInput
              label="片名或来源编号"
              value={term}
              onChange={(e) => setTerm(e.target.value)}
            />
            <Button
              disabled={busy || !term}
              onClick={() =>
                run(async () => {
                  const result = await call<SearchResult>(lib.id, "search", {
                    item: { kind: current.request.kind, query: term, languages },
                  });
                  setHits(result.candidates);
                  setNotice(
                    result.notes.join(" ") || (!result.candidates.length ? "未找到候选" : ""),
                  );
                })
              }
            >
              搜索候选
            </Button>
          </Group>
          {hits.map((hit) => (
            <article key={hit.provider + hit.id}>
              {hit.cover_url?.startsWith("https://") && (
                <img
                  loading="lazy"
                  referrerPolicy="no-referrer"
                  height={80}
                  alt=""
                  src={hit.cover_url}
                />
              )}
              <div>
                {hit.title}
                <small>
                  {hit.provider} · {hit.id} · {hit.year} {hit.original_languages.join(" / ")}
                </small>
              </div>
              <Button
                size="xs"
                disabled={busy}
                onClick={() => run(() => correction(hit.provider, hit.id))}
              >
                选用
              </Button>
            </article>
          ))}
          {corrections}
        </>
      )}
    </>
  );
}
