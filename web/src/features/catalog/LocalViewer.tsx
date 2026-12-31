import { Button, Modal } from "@mantine/core";
import { useQuery } from "@tanstack/react-query";
import { lazy, Suspense, useCallback, useId, useState } from "react";
import { ListMusic } from "lucide-react";
import { localMediaOptions } from "../../api/localMedia";
import { api } from "../../api/client";
import type { CatalogItem, ContentUnit, Library } from "../../gen/mymedia/v1/system_pb";
import { loadUnits, mediaSource } from "../localMedia/player";
import { checkpoint } from "../localMedia/progress";
import type { Checkpoint } from "../localMedia/progress";
import { useProgress } from "../localMedia/useProgress";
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
  const viewer = useId();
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
  const total = current?.total ?? directory.data?.length ?? 0;
  const position = useQuery({
    queryKey: ["viewerProgress", viewer, item.id, item.revision],
    enabled: !!total,
    queryFn: () => checkpoint(item, total),
    networkMode: "always",
    staleTime: Infinity,
    gcTime: 0,
  });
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
            onChange={(event) => setFile(Number(event.currentTarget.value))}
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
        {position.data && (comic || directory.data) ? (
          <Playback
            key={item.id + item.revision}
            item={item}
            lib={lib}
            total={total}
            units={directory.data ?? []}
            initial={position.data}
            start={start}
            resume={resume}
            autoPlay={!!queue}
            onFinish={queue && file + 1 < queue.length ? () => setFile(file + 1) : undefined}
            onPreviousFile={file ? () => setFile(file - 1) : undefined}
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

function Playback({
  lib,
  item,
  initial,
  total,
  units,
  start,
  resume,
  autoPlay,
  onFinish,
  onPreviousFile,
}: Pick<Props, "item" | "lib" | "start" | "resume"> & {
  initial: Checkpoint;
  total: number;
  units: ContentUnit[];
  autoPlay: boolean;
  onFinish?: () => void;
  onPreviousFile?: () => void;
}) {
  const [index, setIndex] = useState(resume ? (initial.index ?? start) : start);
  const [continuing, setContinuing] = useState(resume && initial.index === index);
  const changeUnit = useCallback((next: number) => {
    setContinuing(false);
    setIndex(next);
  }, []);
  const { report, status } = useProgress(item, initial);
  const navigation = {
    item,
    index,
    onIndexChange: changeUnit,
    source: mediaSource(lib.kind, item),
    report,
  };
  const Player = lib.kind === "music" ? MusicPlayer : NovelReader;
  return (
    <>
      {status !== "online" && (
        <div className="localSyncStatus" role="status">
          {status === "conflict"
            ? "其他设备已更新进度，关闭后可继续最新位置。"
            : "进度暂时无法同步，将在本机记录。"}
        </div>
      )}
      {lib.kind === "comic" ? (
        <ComicReader {...navigation} total={total} />
      ) : (
        <Player
          {...navigation}
          lib={lib}
          units={units}
          resume={continuing}
          initial={initial.progress}
          autoPlay={autoPlay}
          onFinish={onFinish}
          onPreviousFile={onPreviousFile}
        />
      )}
    </>
  );
}
