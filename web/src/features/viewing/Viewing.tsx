import { VisuallyHidden } from "@mantine/core";
import { useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { useEffect, useState } from "react";
import { statusOptions } from "../../api/client";
import { describe } from "../common/status";
import { FilterChips } from "../ui/FilterChips";
import { Notice } from "../ui/Notice";
import { Bookmarks } from "./bookmarks/Bookmarks";
import { Continuing } from "./continuing/Continuing";
import { Favorites } from "./favorites/Favorites";
import { History } from "./history/History";
import { pages } from "./pages";
import type { ViewingPage } from "./pages";
import { Playlists } from "./playlists/Playlists";
import "./viewing.css";

const panels = {
  progress: Continuing,
  history: History,
  bookmarks: Bookmarks,
  favorites: Favorites,
  playlists: Playlists,
};

type Props = { page?: ViewingPage; onChange: (page: ViewingPage) => void };

export function Viewing({ page = "progress", onChange }: Props) {
  const status = useQuery({ ...statusOptions, networkMode: "always" });
  const ready = status.data?.initialized;
  const [opened, setOpened] = useState(false);
  // The shell polls GetStatus. A busy probe also reports initialized=false.
  // A transient failure must not unmount an editor with unsaved changes.
  useEffect(() => {
    if (ready) setOpened(true);
  }, [ready]);
  const database = status.data?.database ?? "";
  const unavailable = status.isError || ["busy", "unavailable", "incompatible"].includes(database);
  const [state, hint] = describe(database);
  const Content = panels[page];
  return (
    <main className="viewing">
      <VisuallyHidden component="h1">观看管理</VisuallyHidden>
      <div className="viewingTabs">
        <FilterChips label="观看管理" options={pages} value={page} onChange={onChange} />
      </div>
      {unavailable && (
        <Notice kind="error" action={{ label: "重试", onClick: () => void status.refetch() }}>
          {status.isError ? "无法连接服务器，请检查网络后重试。" : `PostgreSQL ${state}。${hint}`}
        </Notice>
      )}
      {status.isPending ? (
        <Notice>正在连接服务器…</Notice>
      ) : ready || (opened && unavailable) ? (
        <Content />
      ) : (
        !unavailable && (
          <Notice>
            请先<Link to="/setup">配置媒体库</Link>，再管理观看记录和片单。
          </Notice>
        )
      )}
    </main>
  );
}
