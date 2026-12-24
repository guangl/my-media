import { MonitorPlay, Radio } from "lucide-react";
import { useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { Button, Group, Progress } from "@mantine/core";
import { mediaRate } from "./status";

type Stream = {
  id: string;
  device: string;
  client: string;
  title: string;
  position: number;
  duration: number;
  buffer: number | null;
  mode: string;
  idle: number;
  bytes: number;
  rate: number;
  mediaBitrate?: number | null;
  sourceBitrate?: number;
  prefetchedBytes?: number | null;
  diagnosis?: string | null;
  drops?: number | null;
  episode: string;
  season: string;
};
const labels: Record<string, string> = {
  direct: "原画直放",
  remux: "换封装",
  audio: "转音轨",
  video: "视频转码",
};

export function Playing() {
  const [error, setError] = useState(false);
  const sessions = useQuery({
    queryKey: ["playing"],
    refetchInterval: 3000,
    queryFn: async ({ signal }) => {
      const res = await fetch("/manage/playback", { signal });
      if (!res.ok) throw new Error();
      return (await res.json()) as Stream[];
    },
  });
  async function stop(session: Stream) {
    if (!confirm("终止 " + session.device + " 的《" + session.title + "》播放会话？")) return;
    try {
      const res = await fetch("/manage/playback/" + session.id + "/stop", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: "{}",
      });
      setError(!res.ok && res.status !== 404);
      await sessions.refetch();
    } catch {
      setError(true);
    }
  }
  return (
    <section className="streams">
      <div className="panelHead">
        <h2>
          <Radio aria-hidden />
          播放会话
        </h2>
        {sessions.isSuccess && <span className="tally">{sessions.data.length}</span>}
      </div>
      {error && <p role="alert">终止操作失败，请重试。</p>}
      {sessions.isError ? (
        <p>播放状态不可用</p>
      ) : sessions.isPending ? (
        <p>正在读取…</p>
      ) : !sessions.data.length ? (
        <div className="idle">
          <MonitorPlay aria-hidden />
          <p>暂无播放会话</p>
        </div>
      ) : (
        sessions.data.map((s) => (
          <article key={s.id}>
            <Group justify="space-between">
              <strong>
                {s.title} {s.episode && "S" + s.season + " E" + s.episode} ·{" "}
                {s.device || "未命名设备"}
              </strong>
              <Button size="xs" color="red" variant="subtle" onClick={() => stop(s)}>
                终止播放
              </Button>
            </Group>
            <p className="playbackStats">
              <span>{s.client || "客户端版本未上报"}</span>
              <span>{labels[s.mode] ?? s.mode}</span>
              <span>{s.idle > 45 ? "空闲 " + s.idle + " 秒" : "近期活跃"}</span>
            </p>
            <Progress
              aria-label={s.title + " 播放进度"}
              value={s.duration > 0 ? (100 * s.position) / s.duration : 0}
              color="cyan"
            />
            <p className="playbackStats">
              <span>
                {Math.floor(s.position)} / {Math.floor(s.duration)} 秒
              </span>
              <span>{mediaRate(s.mediaBitrate, s.sourceBitrate)}</span>
              <span>传输速度 {((s.rate * 8) / 1e6).toFixed(2)} Mbps</span>
              <span>已传输 {(s.bytes / 1048576).toFixed(1)} MiB</span>
              <span>缓冲 {s.buffer === null ? "未上报" : s.buffer + " 秒"}</span>
              {!!s.prefetchedBytes && (
                <span>额外预取 {(s.prefetchedBytes / 1048576).toFixed(1)} MiB</span>
              )}
              {s.diagnosis && (
                <span role="status">
                  {s.diagnosis}
                  {s.drops != null && ` · 累计丢帧 ${s.drops}`}
                </span>
              )}
            </p>
          </article>
        ))
      )}
    </section>
  );
}
