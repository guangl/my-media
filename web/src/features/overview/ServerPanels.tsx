import { HardDrive, Server } from "lucide-react";
import type { GetStatusResponse } from "../../gen/mymedia/v1/system_pb";
import { capacity, diskUsage } from "../common/status";
import { PanelHeader } from "../ui/Panel";
import type { Report } from "./Summary";
import { Notice } from "../ui/Notice";

export function StoragePanel({
  data,
  disk: volume,
  loading,
}: {
  data: GetStatusResponse;
  disk?: Report["runtime"]["disk"];
  loading: boolean;
}) {
  const disk = diskUsage(volume);
  return (
    <section className="volume">
      <PanelHeader icon={HardDrive} title="存储空间" actions={<small>数据盘</small>} />
      {disk ? (
        <div className="usage">
          <div className="dial">
            <svg viewBox="0 0 112 112" aria-hidden="true">
              <circle cx="56" cy="56" r="49" />
              <circle
                cx="56"
                cy="56"
                r="49"
                pathLength="100"
                strokeDasharray={disk.percent + " 100"}
                stroke={disk.percent >= 90 ? "var(--amber)" : "var(--accent)"}
              />
            </svg>
            <strong>{disk.percent}%</strong>
            <small>已用</small>
          </div>
          <dl>
            <div>
              <dt>已用</dt>
              <dd>{disk.used}</dd>
            </div>
            <div>
              <dt>可用</dt>
              <dd>{disk.free}</dd>
            </div>
            <div>
              <dt>总计</dt>
              <dd>{disk.total}</dd>
            </div>
          </dl>
        </div>
      ) : (
        <Notice kind={loading ? "info" : "warning"}>
          {loading ? "正在读取容量…" : "暂时无法读取磁盘容量"}
        </Notice>
      )}

      <div className="cache">
        <small>派生缓存</small>
        <span>
          {capacity(data.cacheMib * 2 ** 20)} / {data.cacheGib} GiB
        </span>
        <progress aria-label="缓存使用量" max={data.cacheGib * 1024} value={data.cacheMib} />
      </div>
    </section>
  );
}

export function HealthPanel({
  data,
  database,
  stats,
}: {
  data: GetStatusResponse;
  database: string;
  stats?: Report["runtime"];
}) {
  return (
    <section className="health">
      <PanelHeader icon={Server} title="服务器状态" actions={<b className="ok">运行中</b>} />
      <dl>
        <div>
          <dt>服务地址</dt>
          <dd>{location.host}</dd>
        </div>
        <div>
          <dt>PostgreSQL</dt>
          <dd className={data.database === "connected" ? "ok" : "warn"}>{database}</dd>
        </div>
        {stats && (
          <div>
            <dt>当前内存</dt>
            <dd>{stats.residentBytes == null ? "未知" : capacity(stats.residentBytes)}</dd>
          </div>
        )}
        {data.initialized && (
          <div>
            <dt>可用请求名额</dt>
            <dd>
              前台 {data.foregroundSlots} · 后台约 {data.backgroundSlots}
            </dd>
          </div>
        )}
      </dl>
    </section>
  );
}
