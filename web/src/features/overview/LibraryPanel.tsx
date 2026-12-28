import { Link } from "@tanstack/react-router";
import { ArrowUpRight, ChevronRight, LibraryBig, Plus, TriangleAlert } from "lucide-react";
import type { Library } from "../../gen/mymedia/v1/system_pb";
import { LibraryArtwork } from "../libraries/LibraryArtwork";
import { PanelHeader } from "../ui/Panel";
import { Notice } from "../ui/Notice";

export function LibraryPanel({
  enabled,
  hint,
  libraries: libs = [],
  loading,
  failed,
}: {
  enabled: boolean;
  hint: string;
  libraries?: Library[];
  loading: boolean;
  failed: boolean;
}) {
  const unavailable = libs.filter((l) => l.unavailable.length);
  return (
    <div className="libraryFocus">
      {enabled && loading ? (
        <Notice>正在读取媒体库…</Notice>
      ) : enabled && failed ? (
        <Notice kind="error">读取媒体库失败，请重新检测。</Notice>
      ) : enabled && libs.length ? (
        <>
          <PanelHeader
            icon={LibraryBig}
            title="我的媒体库"
            actions={
              <Link to="/setup">
                管理媒体库
                <ChevronRight aria-hidden size={16} />
              </Link>
            }
          />
          {unavailable.length > 0 && (
            <Link className="warn pathAlert" to="/setup">
              <TriangleAlert size={18} aria-hidden />
              {unavailable.map((l) => l.name).join("、")} 有目录不可用，检查路径
            </Link>
          )}
          <div className="shelves">
            {libs.map((l) => (
              <Link
                key={l.id}
                className="cover"
                title={l.name}
                to="/catalog"
                search={{ library: l.id }}
              >
                <LibraryArtwork lib={l} />
                <ArrowUpRight aria-hidden size={20} />
                <span>
                  {l.name}
                  <small>{l.unavailable.length ? "目录不可用" : l.roots.length + " 个目录"}</small>
                </span>
              </Link>
            ))}
          </div>
        </>
      ) : (
        <section className="welcome">
          <div className="posterStack" aria-hidden="true">
            <img src="/art/series.svg" alt="" />
            <img src="/art/movie.svg" alt="" />
            <img src="/art/anime.svg" alt="" />
          </div>
          <h2>{enabled ? "添加第一个媒体库" : "设置你的媒体服务器"}</h2>
          <p>{enabled ? "选择媒体目录，自动扫描影片并整理资料。" : hint}</p>
          <Link to="/setup" hash={enabled ? "new-library" : undefined}>
            <Plus size={19} aria-hidden />
            {enabled ? "添加媒体库" : "开始配置"}
          </Link>
        </section>
      )}
    </div>
  );
}
