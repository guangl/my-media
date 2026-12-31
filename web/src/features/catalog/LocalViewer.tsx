import { Button, Modal } from "@mantine/core";
import { useQuery } from "@tanstack/react-query";
import { lazy, Suspense, useState } from "react";
import { ListMusic } from "lucide-react";
import { localMediaOptions } from "../../api/localMedia";
import { api } from "../../api/client";
import type { CatalogItem, ContentUnit, Library } from "../../gen/mymedia/v1/system_pb";
import { loadUnits, mediaSource } from "../localMedia/player";
import { Notice } from "../ui/Notice";

const ComicReader = lazy(() =>
  import("../comics/ComicReader").then((m) => ({ default: m.ComicReader })),
);
const MusicPlayer = lazy(() =>
  import("../music/MusicPlayer").then((m) => ({ default: m.MusicPlayer })),
);
const NovelReader = lazy(() =>
  import("../novels/NovelReader").then((m) => ({ default: m.NovelReader })),
);

type Props = {
  lib: Library;
  item: CatalogItem;
  current?: { contents: ContentUnit[]; total: number };
  queue?: CatalogItem[];
  offset: number;
  start: number;
  resume: boolean;
  onClose: () => void;
};

export function PlaySelection({ lib, selection }: { lib: Library; selection: CatalogItem[] }) {
  const [queue, setQueue] = useState<CatalogItem[]>();
  const enabled = useQuery(localMediaOptions).data;
  const available = selection.filter((item) => item.state === "indexed");
  if (!enabled) return null;
  return (
    <>
      <Button
        disabled={!available.length}
        leftSection={<ListMusic aria-hidden size={17} />}
        onClick={() => setQueue(available)}
      >
        播放所选 · {available.length}
      </Button>
      {queue && (
        <LocalViewer
          lib={lib}
          item={queue[0]}
          offset={0}
          start={0}
          queue={queue}
          resume={false}
          onClose={() => setQueue(undefined)}
        />
      )}
    </>
  );
}

export function LocalViewer({
  lib,
  item: initial,
  current,
  offset,
  start,
  resume,
  queue,
  onClose,
}: Props) {
  const [file, setFile] = useState(0);
  const item = queue?.[file] ?? initial;
  const [index, setIndex] = useState(start);
  function changeFile(next: number) {
    setIndex(0);
    setFile(next);
  }
  const comic = lib.kind === "comic";
  const music = lib.kind === "music";
  const directory = useQuery({
    enabled: !comic,
    queryKey: ["localDirectory", lib.id, item.id, item.revision, current?.total],
    queryFn: async ({ signal }) => {
      const read = (offset: number) =>
        api.catalog({ libraryId: lib.id, contentsId: item.id, offset }, { signal });
      const page = current ?? (await read(0));
      if (!page.total) throw new Error("目录为空");
      return loadUnits(page, offset, read);
    },
    staleTime: Infinity,
    gcTime: 30000,
  });
  const navigation = { item, index, onIndexChange: setIndex, source: mediaSource(lib.kind, item) };
  const Player = music ? MusicPlayer : NovelReader;
  const loading = <Notice>正在打开{music ? "播放器" : "阅读器"}…</Notice>;
  return (
    <Modal
      opened
      fullScreen
      padding={0}
      zIndex={300}
      onClose={onClose}
      closeButtonProps={{ "aria-label": music ? "关闭播放器" : "关闭阅读器" }}
      title={
        queue ? (
          <select
            aria-label="播放队列"
            value={file}
            onChange={(event) => changeFile(Number(event.currentTarget.value))}
          >
            {queue.map((entry, i) => (
              <option key={entry.id} value={i}>
                {i + 1} / {queue.length}　{entry.title}
              </option>
            ))}
          </select>
        ) : (
          <span title={item.title}>{item.title}</span>
        )
      }
      classNames={{
        content: "localViewer",
        header: "localViewerHeader",
        title: "localViewerTitle",
        body: "localViewerBody",
      }}
    >
      <Suspense fallback={loading}>
        {comic && current ? (
          <ComicReader {...navigation} total={current.total} />
        ) : directory.data ? (
          <Player
            {...navigation}
            lib={lib}
            units={directory.data}
            resume={resume}
            autoPlay={!!queue}
            onFinish={queue && file + 1 < queue.length ? () => changeFile(file + 1) : undefined}
            onPreviousFile={file ? () => changeFile(file - 1) : undefined}
          />
        ) : directory.isError ? (
          <Notice kind="error" action={{ label: "重试", onClick: () => void directory.refetch() }}>
            无法载入完整目录，请重试或重新打开条目。
          </Notice>
        ) : (
          loading
        )}
      </Suspense>
    </Modal>
  );
}
