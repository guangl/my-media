import { Settings } from "./Settings";
import { Link } from "@tanstack/react-router";
import { useQuery } from "@tanstack/react-query";
import { statusOptions } from "../../api/client";
import { Connection } from "./Connection";
import { Libraries } from "./Libraries";

export function Setup() {
  const state = useQuery(statusOptions);
  const data = state.data;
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
      {!data ? (
        <p>{state.isError ? "服务不可用，请检查连接" : "正在检查服务…"}</p>
      ) : data.initialized ? (
        <>
          <Settings data={data} refresh={() => void state.refetch()} />
          <Libraries root={data.mediaRoot} />
        </>
      ) : (
        <Connection managed={data.managedConnection} refresh={() => void state.refetch()} />
      )}
    </main>
  );
}
