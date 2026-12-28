import { Notice } from "../ui/Notice";
import { describe } from "../common/status";
import { Link } from "@tanstack/react-router";
import { useQuery } from "@tanstack/react-query";
import { statusOptions } from "../../api/client";
import { Connection } from "./Connection";
import { Libraries } from "../configuration/Libraries";

export function Setup() {
  const state = useQuery(statusOptions);
  const data = state.data;
  const [status, hint] = describe(data?.database ?? "");
  return (
    <main className="setup">
      <div className="heading">
        <h1>{!data ? "检查配置" : data.initialized ? "媒体库" : "首次配置"}</h1>
        {data?.initialized ? (
          <a href="#new-library">＋ 添加媒体库</a>
        ) : (
          <Link to="/">返回概览</Link>
        )}
      </div>
      {state.isError ||
      (data && ["busy", "unavailable", "incompatible"].includes(data.database)) ? (
        <Notice
          kind="error"
          action={{
            label: "重新检测",
            onClick: () => void state.refetch(),
            disabled: state.isFetching,
          }}
        >
          {state.isError ? "服务不可用，请检查连接" : `PostgreSQL ${status}。${hint}`}
        </Notice>
      ) : !data ? (
        <Notice>正在检查服务…</Notice>
      ) : data.initialized ? (
        <Libraries />
      ) : (
        <Connection managed={data.managedConnection} refresh={() => void state.refetch()} />
      )}
    </main>
  );
}
