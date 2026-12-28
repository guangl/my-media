import { readJson } from "../../api/management";
import { useQuery } from "@tanstack/react-query";
import { Button, TextInput, Stack } from "@mantine/core";
import { useAction } from "../common/useAction";
import { ActionNotice, Notice } from "../ui/Notice";
import { Panel } from "../ui/Panel";

type Connections = {
  host: string;
  port: number;
  user: string;
  database: string;
  source: string;
};
async function connections(): Promise<Connections> {
  return readJson("/manage/connections", { cache: "no-store" });
}

export function Services() {
  const info = useQuery({ queryKey: ["connections"], queryFn: connections, retry: false });
  const pg = info.data;
  const postgres = useAction();
  return (
    <Panel id="database" title="数据库">
      <Stack gap="sm">
        <details className="serviceCard">
          <summary aria-label="PostgreSQL 连接设置">
            <span>
              <strong>PostgreSQL · 主数据库</strong>
              <span className="serviceDescription">
                保存媒体库和观看进度。更换连接不会自动迁移数据。
              </span>
            </span>
            <span className="serviceState">
              {pg ? "已连接" : info.isError ? "检测失败" : "读取中"}
            </span>
          </summary>
          {pg && (
            <>
              <div className="pair">
                <TextInput label="数据库主机" readOnly value={pg.host} />
                <TextInput label="数据库端口" readOnly value={pg.port} />
                <TextInput label="数据库名称" readOnly value={pg.database} />
                <TextInput label="数据库用户" readOnly value={pg.user} />
              </div>
              <p>
                {pg.source === "MYMEDIA_DATABASE_URL"
                  ? "由服务端环境变量 MYMEDIA_DATABASE_URL 管理。请在 Docker Compose 的环境变量或 env_file 中修改，重新创建容器后生效。"
                  : "连接保存在服务端 " + pg.source + "，修改后重启服务生效。"}
              </p>
            </>
          )}
          <Button
            loading={postgres.busy}
            onClick={() =>
              postgres.run(async () => {
                const result = await info.refetch();
                return result.isError
                  ? { error: "连接失败，请检查 PostgreSQL 服务和连接配置" }
                  : "PostgreSQL 查询成功";
              })
            }
          >
            测试数据库连接
          </Button>
          <ActionNotice result={postgres.feedback} />
        </details>
        {info.isError && <Notice kind="error">连接信息读取失败，请重新测试数据库连接。</Notice>}
      </Stack>
    </Panel>
  );
}
