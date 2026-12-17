import { NativeSelect } from "@mantine/core";
import { useState } from "react";
import type { Snapshot } from "./model";

const labels: Record<string, string> = {
  title: "片名",
  description: "简介",
  release_date: "上映日期",
  end_date: "完结日期",
  title_original: "原片名",
  title_en: "英文名",
  title_ja: "日文名",
  original_languages: "原始语言",
  countries: "国家或地区",
  episodes: "分集",
  rating: "评分",
  imdb_rating: "IMDb 评分",
  genres: "类型",
  tags: "标签",
  studio: "制作公司",
  cast: "演员",
  characters: "角色",
  voices: "配音",
  runtime_minutes: "片长（分钟）",
  credits: "演职员",
  directors: "导演",
  writers: "编剧",
  producers: "制片人",
  videos: "视频",
  trailer_url: "预告片",
  cover_url: "封面",
  backdrop_url: "背景图",
  logo_url: "标志",
  landscape_url: "横版海报",
  status: "播出状态",
  episode_count: "集数",
  season_count: "季数",
  collection: "合集",
  tagline: "宣传语",
  official_url: "官方网站",
  official_rating: "分级",
  network: "播出平台",
  series: "系列",
  aliases: "别名",
  gallery: "剧照",
  poster_url: "海报",
  watch_providers_source: "播放平台",
  label: "厂牌",
};
const sourceStates: Record<string, string> = {
  ok: "成功",
  partial: "部分成功",
  not_found: "未找到",
  unavailable: "暂不可用",
};

function ValueView({ value }: { value: unknown }) {
  if (typeof value === "string" && value.startsWith("https://"))
    return (
      <a target="_blank" rel="noreferrer" href={value}>
        打开链接 ↗
      </a>
    );
  if (Array.isArray(value) && value.every((x) => typeof x === "string")) return value.join("、");
  if (typeof value !== "object" || !value) return String(value);
  if ("value" in value && "scale" in value)
    return (
      String(value.value) +
      " / " +
      String(value.scale) +
      ("count" in value ? " · " + String(value.count) + " 人" : "")
    );
  return (
    <details>
      <summary>展开资料{Array.isArray(value) ? " (" + value.length + ")" : ""}</summary>
      <pre>{JSON.stringify(value, null, 2)}</pre>
    </details>
  );
}
export function SnapshotView({ record }: { record: Snapshot }) {
  const [lang, setLang] = useState("");
  const localized = record.localized_metadata[lang] ?? {};
  const origins = record.localized_sources?.[lang] ?? {};
  const cover = record.fields.poster_url ?? record.fields.cover_url;
  return (
    <>
      <div className="snapshot">
        {typeof cover === "string" && cover.startsWith("https://") && (
          <img width="84" alt="作品封面" referrerPolicy="no-referrer" src={cover} />
        )}
        <div className="job">
          <NativeSelect
            label="查看语言"
            value={lang}
            onChange={(e) => setLang(e.target.value)}
            data={[
              { label: "首选资料", value: "" },
              ...Object.keys(record.localized_metadata).map((value) => ({ value, label: value })),
            ]}
          />
          {record.sources.map((s, i) => (
            <small key={i}>
              <a href={s.url} target="_blank" rel="noreferrer">
                {s.provider}
              </a>{" "}
              · {sourceStates[s.status] ?? s.status} {s.note}
            </small>
          ))}
        </div>
      </div>
      <section>
        {Object.entries(record.fields).map(([key, value]) => (
          <article key={key}>
            <div className="fieldName">
              <b>{labels[key] ?? key.replaceAll("_", " ").toUpperCase()}</b>
              <small>{origins[key] ?? record.field_sources[key]}</small>
            </div>
            <div className="job">
              {key === "episodes" && Array.isArray(value) ? (
                <details>
                  <summary>查看 {value.length} 集</summary>
                  {value.map((ep, i) => (
                    <div key={i}>
                      <strong>
                        {ep.season === 0 ? "特别篇" : ep.season ? "第 " + ep.season + " 季" : ""} 第{" "}
                        {ep.number} 集 · {localized["episodes/" + i + "/title"] ?? ep.title}
                      </strong>
                      <p>{localized["episodes/" + i + "/description"] ?? ep.description}</p>
                    </div>
                  ))}
                </details>
              ) : (
                <ValueView value={localized[key] ?? value} />
              )}
            </div>
          </article>
        ))}
      </section>
      <details>
        <summary>查看原始来源</summary>
        <pre>{JSON.stringify(record.sources, null, 2)}</pre>
      </details>
    </>
  );
}
