import { createRootRoute, Link, Outlet } from "@tanstack/react-router";
import { useQuery } from "@tanstack/react-query";
import {
  LayoutDashboard,
  LibraryBig,
  Clapperboard,
  CalendarDays,
  ListChecks,
  UserRound,
  Server,
  Settings,
} from "lucide-react";
import { statusOptions } from "../api/client";
export const Route = createRootRoute({ component: Shell });
const links = [
  ["/", "概览", LayoutDashboard],
  ["/setup", "媒体库", LibraryBig],
  ["/catalog", "入库", Clapperboard],
  ["/subscriptions", "订阅", CalendarDays],
  ["/tasks", "任务", ListChecks],
  ["/viewing", "我的", UserRound],
  ["/settings", "设置", Settings],
] as const;
function Shell() {
  const status = useQuery({ ...statusOptions, refetchInterval: 30000 });
  return (
    <>
      <a href="#content" className="skip">
        跳至内容
      </a>
      <header>
        <Link className="brand" to="/">
          <img alt="" src="/mark.svg" width="38" height="38" />
          片屿
        </Link>
        <nav aria-label="管理">
          {links.map(([to, label, Icon]) => (
            <Link key={to} to={to} activeOptions={{ exact: true, includeSearch: false }}>
              <Icon size={21} aria-hidden />
              {label}
            </Link>
          ))}
        </nav>
        <div className="host">
          <Server size={20} aria-hidden />
          <div>
            {status.data?.serverName || "片屿"}
            <small className={status.isError ? "warn" : "ok"}>
              {status.isError ? "服务离线" : status.data ? "服务在线" : "正在连接"}
            </small>
          </div>
        </div>
      </header>
      <div id="content" tabIndex={-1}>
        <Outlet />
      </div>
    </>
  );
}
