import { SearchField } from "../ui/SearchField";
import { useRef, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { Button, Checkbox, FileButton, Group, Select, Textarea, TextInput } from "@mantine/core";
import type { CatalogItem, Library } from "../../gen/mymedia/v1/system_pb";
import { providers } from "../libraries/options";
import { call, kinds, lines, previewLibrary } from "./model";
import type { Kind, Work } from "./model";
import type { ReactNode } from "react";
import type { HarvestActions } from "./actions";

export function useHarvestDraft(lib: Library) {
  const [kind, setKind] = useState<Kind>(
    lib.roots.some((root) => root.endsWith("/.private-video"))
      ? "av"
      : lib.kind === "movie" || lib.kind === "documentary"
        ? "movie"
        : "series",
  );
  const [langs, setLangs] = useState(lib.language || "zh-CN");
  const [ai, setAi] = useState(false);
  const [input, setInput] = useState("");
  const [missing, setMissing] = useState("");
  const [source, setSource] = useState("");
  const [preview, setPreview] = useState<Work[]>([]);
  const [omit, setOmit] = useState<number[]>([]);
  const [find, setFind] = useState("");
  const [autoExport, setAutoExport] = useState(false);
  const config = useQuery({
    queryKey: ["harvest-settings", lib.id],
    queryFn: () => call<{ ai: boolean; translation: boolean }>(lib.id, "settings"),
  });
  const languages = langs.split(/[ ,，]+/).filter(Boolean);
  const visible = preview
    .map((work, i) => ({ work, i }))
    .filter(({ work }) =>
      [work.query, ...(work.source_files ?? [])].some((s) =>
        s.toLowerCase().includes(find.toLowerCase()),
      ),
    );
  function show(values: Work[]) {
    setPreview(values);
    setFind("");
    setOmit([]);
  }
  return {
    kind,
    setKind,
    langs,
    setLangs,
    ai,
    setAi,
    input,
    setInput,
    missing,
    setMissing,
    source,
    setSource,
    preview,
    omit,
    setOmit,
    find,
    setFind,
    autoExport,
    setAutoExport,
    config,
    languages,
    visible,
    show,
  };
}
type Props = {
  lib: Library;
  selection: CatalogItem[];
  draft: ReturnType<typeof useHarvestDraft>;
  exports: ReactNode;
  exportOptions: () => object;
  history: (id: string) => void;
};
export function HarvestDraft({
  lib,
  selection,
  draft,
  exports,
  exportOptions,
  history,
  run,
  busy,
  setNotice,
}: Props & HarvestActions) {
  const {
    kind,
    setKind,
    langs,
    setLangs,
    ai,
    setAi,
    input,
    setInput,
    missing,
    setMissing,
    source,
    setSource,
    preview,
    omit,
    setOmit,
    find,
    setFind,
    autoExport,
    setAutoExport,
    config,
    languages,
    visible,
    show,
  } = draft;
  const resetFolder = useRef<() => void>(null);
  async function loadLibrary(filter: { missing: string } | { targets: CatalogItem[] }) {
    const { works, count } = await previewLibrary(lib.id, kind, filter);
    show(works);
    setNotice("找到 " + works.length + " 部作品，共 " + count + " 个文件");
  }
  async function submit() {
    const items = preview
      .filter((_, i) => !omit.includes(i))
      .map((w) => ({
        ...w,
        languages,
        provider: w.provider || (w.kind !== "av" && source ? source : undefined),
        ai: ai && w.kind !== "av",
        export: autoExport ? exportOptions() : undefined,
      }));
    const result = await call<{ batch: string; count: number }>(lib.id, "submit", { items });
    history(result.batch);
    setNotice("已提交 " + result.count + " 部作品", "success");
    show([]);
    setInput("");
  }
  return (
    <>
      <div className="harvestFields">
        <Select
          label="默认类型"
          value={kind}
          data={Object.entries(kinds).map(([value, label]) => ({ value, label }))}
          onChange={(next) => setKind((next ?? "") as Kind)}
        />
        <Select
          label="影视来源"
          value={source}
          onChange={(next) => setSource(next ?? "")}
          data={[{ value: "", label: "全部来源" }, ...providers.slice(1)]}
        />
        <TextInput
          label="语言（首项优先）"
          value={langs}
          onChange={(e) => setLangs(e.target.value)}
        />
      </div>
      <small>
        最多 8 种语言，用逗号分隔。
        {config.data?.translation
          ? "将缺失译文发送给已配置的翻译服务。"
          : "未配置翻译服务，使用来源译文及原文。"}{" "}
        番号会查询 R18.dev、JAVDatabase 和 JavDB。
      </small>
      <Group>
        {config.data?.ai && (
          <Checkbox
            label="允许 AI 用片名、年份和候选消歧"
            checked={ai}
            onChange={(e) => setAi(e.target.checked)}
          />
        )}
        {["tmdb", "bangumi"].includes(source) && (
          <Button
            variant="subtle"
            size="xs"
            onClick={() =>
              run(async () => {
                await call(lib.id, "validate", { provider: source });
                setNotice("已验证保存的凭据", "success");
              })
            }
          >
            验证来源凭据
          </Button>
        )}
      </Group>
      <Group align="end">
        <Select
          label="从当前媒体库筛选"
          value={missing}
          onChange={(next) => setMissing(next ?? "")}
          data={[
            { value: "", label: "所有可用文件" },
            { value: "unmatched", label: "未匹配" },
            { value: "poster", label: "缺少海报" },
            { value: "summary", label: "缺少简介" },
            { value: "episode", label: "缺少分集简介" },
          ]}
        />
        <Button disabled={busy} variant="light" onClick={() => run(() => loadLibrary({ missing }))}>
          预览片库
        </Button>
      </Group>
      <Textarea
        label="每行一部作品"
        minRows={4}
        value={input}
        placeholder={"电影：寄生虫 (2019)\n剧集：Dark\ntmdb:496243"}
        onChange={(e) => setInput(e.currentTarget.value)}
      />
      <Group>
        <Button variant="light" disabled={!input.trim()} onClick={() => show(lines(input, kind))}>
          预览清单
        </Button>
        <Button
          variant="light"
          disabled={busy || !selection.length}
          onClick={() => run(() => loadLibrary({ targets: selection }))}
        >
          使用库内所选 ({selection.length})
        </Button>
        <FileButton
          multiple
          disabled={busy}
          ref={(el) => el?.setAttribute("webkitdirectory", "")}
          resetRef={resetFolder}
          onChange={(files) => {
            const paths = files.map((f) => f.webkitRelativePath);
            resetFolder.current?.();
            if (!paths.length) return;
            void run(async () => {
              const r = await call<{
                works: Work[];
                skipped: number;
                unrecognized: string[];
              }>(lib.id, "preview", { paths });
              show(r.works);
              setNotice(
                "已跳过 " + r.skipped + " 个文件 " + r.unrecognized.join("、"),
                r.skipped ? "warning" : "info",
              );
            });
          }}
        >
          {(props) => (
            <Button type="button" variant="default" {...props}>
              选择文件夹
            </Button>
          )}
        </FileButton>
      </Group>
      <small>
        文件夹只提交相对文件名。库内所选会沿用已有匹配。关闭面板后，已提交的任务继续执行。
      </small>
      <Checkbox
        label="采集完成后自动保存到服务端数据目录"
        checked={autoExport}
        onChange={(e) => setAutoExport(e.target.checked)}
      />
      {autoExport && exports}
      {preview.length > 0 && (
        <>
          <Group justify="space-between">
            <b>
              已选 {preview.length - omit.length} / {preview.length} 部
            </b>
            <Button size="xs" variant="subtle" onClick={() => setOmit([])}>
              全选
            </Button>
            <Button
              size="xs"
              variant="subtle"
              onClick={() =>
                setOmit(preview.map((_, i) => i).filter((i) => !visible.some((v) => v.i === i)))
              }
            >
              仅选当前结果
            </Button>
          </Group>
          <SearchField
            aria-label="查找片名或文件"
            placeholder="查找片名或文件"
            value={find}
            onChange={setFind}
          />
          <section>
            {visible.map(({ work: w, i }) => (
              <article key={i}>
                <Checkbox
                  label={kinds[w.kind] + " · " + w.query}
                  checked={!omit.includes(i)}
                  onChange={(e) =>
                    setOmit(e.target.checked ? omit.filter((x) => x !== i) : [...omit, i])
                  }
                />
                {!!w.source_files?.length && (
                  <details>
                    <summary>{w.source_files.length} 个文件</summary>
                    {w.source_files.map((f, n) => (
                      <div key={n}>{f}</div>
                    ))}
                  </details>
                )}
              </article>
            ))}
          </section>
          {preview.length - omit.length > 2000 && (
            <small>每批最多 2,000 部，请筛选后点击「仅选当前结果」。</small>
          )}
          <Button
            disabled={busy || omit.length === preview.length || preview.length - omit.length > 2000}
            onClick={() => run(submit)}
          >
            开始采集
          </Button>
        </>
      )}
    </>
  );
}
