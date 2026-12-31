import { useState } from "react";
import { Pager } from "../ui/Pager";
import { episodeCode, missingEpisodes, unknownCount } from "./inventory";
import type { Season, Work } from "./inventory";

const pageSize = 20;

function SeasonDetails({ season }: { season: Season }) {
  const [page, setPage] = useState(0);
  const missing = missingEpisodes(season);
  const offset = page < missing.length ? page : 0;
  return (
    <div className="episodeSeason">
      <div className="episodeStats">
        <strong>第 {season.season} 季</strong>
        {season.ignored ? (
          <span>已忽略</span>
        ) : (
          <>
            <span>已收录 {season.present} 集</span>
            {season.missing > 0 && <span className="warn">缺 {season.missing} 集</span>}
            {season.unknown > 0 && <span>待核实 {season.unknown} 集</span>}
            {season.upcoming && <span>下次播出 {season.upcoming}</span>}
          </>
        )}
      </div>
      {season.uncertain && !season.ignored && <p>多季共用同一 Bangumi 编号，季集映射待核实。</p>}
      {missing.slice(offset, offset + pageSize).map((episode) => (
        <div className="episodeLine" key={episode.episode}>
          <span>{episodeCode(season.season, episode.episode)}</span>
          <div>
            <strong>{episode.title || "暂无分集名称"}</strong>
            {episode.action === "expected" && <small>手动标记应收录</small>}
            {episode.summary && <p>{episode.summary}</p>}
          </div>
          {episode.date ? <time>{episode.date}</time> : <span>日期未知</span>}
        </div>
      ))}
      {missing.length > pageSize && (
        <Pager
          label={"第 " + season.season + " 季缺集分页"}
          offset={offset}
          pageSize={pageSize}
          total={missing.length}
          onChange={setPage}
        />
      )}
    </div>
  );
}

export function EpisodeWork({
  work,
  related,
  expanded,
}: {
  work: Work;
  related: boolean;
  expanded: boolean;
}) {
  const [open, setOpen] = useState(expanded);
  const unknown = unknownCount(work);
  return (
    <details open={open} onToggle={(event) => setOpen(event.currentTarget.open)}>
      <summary>
        <span>
          <strong>{work.series}</strong>
          {work.year && <small>{work.year}</small>}
        </span>
        {related ? (
          <span>{work.related.length} 项</span>
        ) : work.muted ? (
          <span>已忽略</span>
        ) : !work.seasons.length ? (
          <span>暂无分集表</span>
        ) : (
          <span className="episodeStats">
            <span>已收录 {work.present} 集</span>
            {work.missing > 0 && <span className="warn">缺 {work.missing} 集</span>}
            {unknown > 0 && <span>待核实 {unknown} 集</span>}
            {work.upcoming && <span>下次播出 {work.upcoming}</span>}
          </span>
        )}
      </summary>
      {open &&
        (related ? (
          work.related.map((entry, i) => (
            <div className="episodeLine" key={i}>
              <span>{entry.relation}</span>
              <strong>{entry.title}</strong>
              <span>Bangumi · {entry.id}</span>
            </div>
          ))
        ) : work.muted ? (
          <p>这部作品已从分集核对中排除。</p>
        ) : !work.seasons.length ? (
          <p>仅找到关联作品，无法判断分集收录情况。</p>
        ) : (
          work.seasons.map((season) => <SeasonDetails key={season.season} season={season} />)
        ))}
    </details>
  );
}
