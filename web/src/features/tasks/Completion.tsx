import { useState } from "react";
import { Button, Checkbox, Group, Select, Stack } from "@mantine/core";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { api } from "../../api/client";
import type { CatalogItem, Library } from "../../gen/mymedia/v1/system_pb";
import { localOnly } from "../libraries/options";
import { seasons } from "../libraries/fields";
import { HarvestDesk } from "../harvest/Harvest";
import { SubtitleJobs } from "../subtitles/SubtitleJobs";
import { Notice } from "../ui/Notice";
import { SearchField } from "../ui/SearchField";

export function Completion() {
  const [library, setLibrary] = useState("");
  const libraries = useQuery({ queryKey: ["libraries"], queryFn: () => api.listLibraries({}) });
  const list = libraries.data?.libraries.filter((l) => !localOnly(l.kind)) ?? [];
  const lib = list.find((l) => l.id === library) ?? list[0];
  return (
    <section className="panel">
      <h1>信息补全</h1>
      {lib ? (
        <Stack>
          <Select
            label="媒体库"
            value={lib.id}
            allowDeselect={false}
            data={list.map((l) => ({ value: l.id, label: l.name }))}
            onChange={(v) => setLibrary(v ?? "")}
          />
          <CompletionScope key={lib.id} lib={lib} />
        </Stack>
      ) : (
        <Notice kind={libraries.isError ? "error" : "info"}>
          {libraries.isError
            ? "读取媒体库失败"
            : libraries.isPending
              ? "正在读取媒体库…"
              : "请先添加视频媒体库"}
        </Notice>
      )}
    </section>
  );
}

function CompletionScope({ lib }: { lib: Library }) {
  const client = useQueryClient();
  const [kind, setKind] = useState("metadata");
  const [scope, setScope] = useState("library");
  const [search, setSearch] = useState("");
  const [query, setQuery] = useState("");
  const [selection, setSelection] = useState<CatalogItem[]>([]);
  const [season, setSeason] = useState("");
  const episodic = ["anime", "series", "documentary"].includes(lib.kind);
  const works = scope === "work";
  const work = works ? selection[0] : undefined;
  const results = useQuery({
    queryKey: ["completion", lib.id, scope, query],
    enabled: scope !== "library",
    queryFn: ({ signal }) =>
      api.catalog({ libraryId: lib.id, query, searchGroup: works ? "series" : "" }, { signal }),
  });
  function reset() {
    setSelection([]);
    setSeason("");
    setQuery("");
    setSearch("");
  }
  return (
    <>
      <Group grow>
        <Select
          label="补全内容"
          value={kind}
          allowDeselect={false}
          data={[
            { value: "metadata", label: "元数据与图片" },
            { value: "subtitle", label: "字幕补全" },
          ]}
          onChange={(v) => {
            setKind(v ?? "metadata");
            setScope("library");
            reset();
          }}
        />
        <Select
          label="处理范围"
          value={scope}
          allowDeselect={false}
          data={[
            { value: "library", label: "整个媒体库" },
            ...(kind === "subtitle" && episodic ? [{ value: "work", label: "指定作品或季" }] : []),
            { value: "files", label: "指定文件" },
          ]}
          onChange={(v) => {
            setScope(v ?? "library");
            reset();
          }}
        />
      </Group>
      {scope !== "library" && (
        <>
          <form
            onSubmit={(e) => {
              e.preventDefault();
              setQuery(search.trim());
            }}
          >
            <Group>
              <SearchField
                aria-label="搜索补全对象"
                placeholder="输入名称或文件名"
                value={search}
                onChange={(value) => {
                  setSearch(value);
                  if (!value) setQuery("");
                }}
              />
              <Button type="submit">查找</Button>
            </Group>
          </form>
          {results.isError ? (
            <Notice kind="error">查询失败，请重试。</Notice>
          ) : results.isPending ? (
            <Notice>查询中…</Notice>
          ) : !results.data.items.length ? (
            <Notice>没有匹配的条目</Notice>
          ) : null}
          <Stack gap="xs" mah={240} style={{ overflowY: "auto" }}>
            {results.data?.items.map((item) => (
              <Checkbox
                key={item.id}
                checked={selection.some((i) => i.id === item.id)}
                label={works ? item.title : item.path.split("/").pop()}
                onChange={(e) => {
                  setSeason("");
                  setSelection(
                    e.target.checked
                      ? works
                        ? [item]
                        : [...selection, item]
                      : selection.filter((i) => i.id !== item.id),
                  );
                }}
                disabled={selection.length >= 100 && !selection.some((i) => i.id === item.id)}
              />
            ))}
          </Stack>
          {results.data?.next && <small>仅显示前 50 项，可缩小搜索范围。</small>}
          {selection.length > 0 && (
            <Group>
              <strong>已选 {selection.length} 项</strong>
              <Button variant="subtle" onClick={reset}>
                清空选择
              </Button>
            </Group>
          )}
          {work && (
            <Select
              label="季"
              value={season}
              data={[
                { value: "", label: "全部季" },
                ...seasons(work).map((v) => ({
                  value: v,
                  label: v === "0" ? "特别篇" : "第 " + v + " 季",
                })),
              ]}
              onChange={(v) => setSeason(v ?? "")}
            />
          )}
        </>
      )}
      {(scope === "library" || selection.length > 0) &&
        (kind === "subtitle" ? (
          <SubtitleJobs
            key={JSON.stringify([scope, work?.workKey, season])}
            library={lib.id}
            selection={works ? [] : selection}
            season={season}
            {...(work ? { work } : {})}
          />
        ) : (
          <HarvestDesk
            key={scope}
            lib={lib}
            selection={selection}
            done={() => {
              void client.invalidateQueries({ queryKey: ["catalog", lib.id] });
              void client.invalidateQueries({ queryKey: ["completion", lib.id] });
              setSelection([]);
            }}
          />
        ))}
    </>
  );
}
