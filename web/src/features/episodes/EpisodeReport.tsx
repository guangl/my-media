import { Button, Drawer, Group, Stack } from "@mantine/core";
import { useQuery } from "@tanstack/react-query";
import { Download, ListChecks, RefreshCw } from "lucide-react";
import { useState } from "react";
import { readJson } from "../../api/management";
import type { Library } from "../../gen/mymedia/v1/system_pb";
import { downloadCsv } from "../common/csv";
import { EmptyState } from "../ui/EmptyState";
import { FilterChips } from "../ui/FilterChips";
import { Notice } from "../ui/Notice";
import { Pager } from "../ui/Pager";
import { SearchField } from "../ui/SearchField";
import { EpisodeWork } from "./EpisodeWork";
import { filterWorks, missingRows, relationRows, scopes, unknownCount } from "./inventory";
import type { Scope, Work } from "./inventory";
import "./episodes.css";

const pageSize = 20;
type LibraryRef = Pick<Library, "id" | "name">;

function Report({ library }: { library: LibraryRef }) {
  const [query, setQuery] = useState("");
  const [scope, setScope] = useState<Scope>("missing");
  const [page, setPage] = useState(0);
  const response = useQuery({
    queryKey: ["episodes", library.id],
    queryFn: ({ signal }) => readJson<Work[]>("/manage/episodes/" + library.id, { signal }),
    staleTime: 0,
    refetchOnWindowFocus: false,
  });
  const works = filterWorks(response.data ?? [], scope, query);
  const offset = page < works.length ? page : 0;
  const related = scope === "related";
  const count = works.reduce((n, w) => n + (related ? w.related.length : w.missing), 0);
  const description =
    scope === "unknown"
      ? "待核实 " + works.reduce((n, w) => n + unknownCount(w), 0) + " 集"
      : scope === "upcoming"
        ? "按下次播出日期排序"
        : related
          ? count + " 项关联"
          : "缺 " + count + " 集";
  const canExport = scope !== "unknown" && scope !== "upcoming";
  const exportName = related ? "关联作品" : "缺集";
  return (
    <Stack className="episodeReport" gap="sm">
      <Group gap="xs">
        <SearchField
          aria-label="搜索核对作品"
          placeholder="作品名或年份"
          value={query}
          onChange={(value) => {
            setQuery(value);
            setPage(0);
          }}
        />
        <Button
          variant="default"
          leftSection={<RefreshCw size={16} aria-hidden />}
          loading={response.isFetching}
          onClick={() => void response.refetch()}
        >
          刷新
        </Button>
      </Group>
      <FilterChips<Scope>
        label="分集核对范围"
        options={scopes}
        value={scope}
        onChange={(value) => {
          setScope(value);
          setPage(0);
        }}
      />
      {response.isError ? (
        <Notice kind="error">分集核对读取失败，请刷新重试。</Notice>
      ) : !response.data ? (
        <Notice>正在核对分集…</Notice>
      ) : !response.data.length ? (
        <EmptyState>当前库还没有可核对的分集或关联资料。</EmptyState>
      ) : (
        <>
          <p>
            {related
              ? "关联作品尚未在各媒体库中匹配到，仅供核对，不计入缺集。"
              : "核对范围为整个媒体库。按分集表和手动修正统计，自动排除未播、待核实、已忽略的分集和特别篇。"}
          </p>
          <Group justify="space-between" gap="xs">
            <strong role="status">
              {works.length} 部作品 · {description}
            </strong>
            {canExport && (
              <Button
                variant="light"
                leftSection={<Download size={16} aria-hidden />}
                disabled={count === 0 || response.isFetching}
                onClick={() =>
                  downloadCsv(
                    "片屿-" + exportName + ".csv",
                    (related ? relationRows : missingRows)(library.name, works),
                  )
                }
              >
                导出{exportName} CSV
              </Button>
            )}
          </Group>
          {!works.length ? (
            <EmptyState>当前条件下没有匹配的作品。</EmptyState>
          ) : (
            <div className="episodeWorks">
              {works.slice(offset, offset + pageSize).map((work, i) => (
                <EpisodeWork
                  key={JSON.stringify([scope, work.series, work.year])}
                  work={work}
                  related={related}
                  expanded={i === 0}
                />
              ))}
            </div>
          )}
          {works.length > pageSize && (
            <Pager
              label="核对作品分页"
              offset={offset}
              pageSize={pageSize}
              total={works.length}
              onChange={setPage}
            >
              当前 {offset + 1}–{Math.min(offset + pageSize, works.length)} 部
              {canExport && " · 导出包含所有匹配页"}
            </Pager>
          )}
        </>
      )}
    </Stack>
  );
}

export function EpisodeReport({ library }: { library: LibraryRef }) {
  const [opened, setOpened] = useState(false);
  return (
    <>
      <Button
        variant="default"
        leftSection={<ListChecks size={18} aria-hidden />}
        onClick={() => setOpened(true)}
      >
        分集核对
      </Button>
      <Drawer
        opened={opened}
        onClose={() => setOpened(false)}
        position="right"
        size="45rem"
        title={"分集核对 · " + library.name}
        closeButtonProps={{ "aria-label": "关闭分集核对" }}
      >
        {opened && <Report library={library} />}
      </Drawer>
    </>
  );
}
