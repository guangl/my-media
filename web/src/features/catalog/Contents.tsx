import { Button } from "@mantine/core";
import { useWindowEvent } from "@mantine/hooks";
import { useQuery } from "@tanstack/react-query";
import { BookOpen, Headphones } from "lucide-react";
import { useState } from "react";
import { api } from "../../api/client";
import { localMediaOptions } from "../../api/localMedia";
import type { CatalogItem, Library } from "../../gen/mymedia/v1/system_pb";
import { lastUnit, mediaSource, pageSize } from "../localMedia/player";
import { checkpoint } from "../localMedia/progress";
import { Notice } from "../ui/Notice";
import { Pager } from "../ui/Pager";
import { LocalViewer } from "./LocalViewer";
import "./contents.css";

export function Contents({ lib, item }: { lib: Library; item: CatalogItem }) {
  const [offset, setOffset] = useState(0);
  const [viewer, open] = useState<{ start: number; resume: boolean }>();
  const enabled = useQuery(localMediaOptions).data;
  const page = useQuery({
    queryKey: ["contents", lib.id, item.id, item.revision, offset],
    queryFn: ({ signal }) =>
      api.catalog({ libraryId: lib.id, contentsId: item.id, offset }, { signal }),
  });
  const total = page.data?.total ?? 0;
  const active = !!enabled && total > 0 && !viewer;
  const progress = useQuery({
    queryKey: ["localProgress", item.id, item.revision],
    enabled: active,
    queryFn: () => checkpoint(item, total),
    staleTime: 0,
    networkMode: "always",
  });
  useWindowEvent("focus", () => {
    if (active) void progress.refetch({ cancelRefetch: false });
  });
  if (!page.data)
    return page.isError ? (
      <Notice kind="error">目录读取失败，请重新打开。</Notice>
    ) : (
      <Notice>正在读取目录…</Notice>
    );
  const { contents } = page.data;
  const music = lib.kind === "music";
  const comic = lib.kind === "comic";
  const last = lastUnit(item, total) ?? progress.data?.index;
  const action = music ? "打开播放器" : "开始阅读";
  const resumeLabel = music ? "继续收听" : "继续阅读";
  const fallback = "/art/" + lib.kind + ".svg";
  return (
    <section className="localContents">
      <div className="localHeading">
        <img
          alt=""
          src={comic && enabled && total ? mediaSource(lib.kind, item) + "0" : fallback}
          onError={({ currentTarget }) => {
            if (currentTarget.getAttribute("src") !== fallback) currentTarget.src = fallback;
          }}
        />
        <div>
          <h3>{item.technical || lib.name}</h3>
          {enabled && total > 0 && (
            <Button
              type="button"
              leftSection={
                music ? <Headphones size={18} aria-hidden /> : <BookOpen size={18} aria-hidden />
              }
              onClick={() => open({ start: 0, resume: true })}
            >
              {last === undefined ? action : resumeLabel}
            </Button>
          )}
          {enabled && last !== undefined && (
            <p>
              上次停在第 {last + 1} {music ? "首" : comic ? "页" : "章"}
              {progress.data?.offline
                ? " · 同步暂不可用"
                : progress.data?.pending || !progress.data?.progress
                  ? " · 本机进度"
                  : " · 已同步"}
            </p>
          )}
        </div>
      </div>
      <h3>
        {{ music: "曲目", comic: "页面", novel: "章节" }[lib.kind]} · {total}
      </h3>
      <ol start={offset + 1} key={offset}>
        {contents.map((unit, i) => {
          const index = offset + i;
          const title =
            (unit.group ? unit.group + " · " : "") +
            unit.title +
            (music ? " · " + (Number(unit.startMs) / 1000).toFixed(2) + " 秒" : "") +
            (unit.line > 0 ? " · 第 " + unit.line + " 行" : "");
          return (
            <li key={index}>
              {enabled ? (
                <button
                  type="button"
                  aria-current={last === index ? "location" : undefined}
                  onClick={() => open({ start: index, resume: false })}
                >
                  {title}
                </button>
              ) : (
                title
              )}
            </li>
          );
        })}
      </ol>
      {total > pageSize && (
        <Pager
          label="目录分页"
          offset={offset}
          pageSize={pageSize}
          total={total}
          hasNext={offset + contents.length < total}
          onChange={setOffset}
          previousLabel="上 100 项"
          nextLabel="下 100 项"
        />
      )}
      {viewer && (
        <LocalViewer
          {...viewer}
          current={page.data}
          offset={offset}
          lib={lib}
          item={item}
          onClose={() => open(undefined)}
        />
      )}
    </section>
  );
}
