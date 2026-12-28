import { Button, Checkbox, Select, Tabs, Textarea, TextInput } from "@mantine/core";
import { useState } from "react";
import { api } from "../../api/client";
import { call } from "../harvest/model";
import type { Hit } from "../harvest/model";
import { providers, fields, localOnly } from "../libraries/options";
import { FilterChips } from "../ui/FilterChips";
import { Notice } from "../ui/Notice";
import { SearchField } from "../ui/SearchField";
import type { Candidate, CatalogItem, Library } from "../../gen/mymedia/v1/system_pb";
import { errorText } from "./errorText";

type EditOptions = {
  provider?: string;
  externalId?: string;
  fields?: { key: string; value: string }[];
  unlock?: string[];
};
export function Editor({
  item,
  single,
  lib,
  act,
}: {
  item: CatalogItem;
  single: boolean;
  lib: Library;
  act: (action: string, extra: EditOptions) => Promise<void>;
}) {
  const [section, setSection] = useState("基本资料");
  const initial: Record<string, string> = {
    ...Object.fromEntries(item.fields.map((f) => [f.key, f.value])),
    series: item.series,
    season: item.season,
    episode: item.episode,
  };
  const [values, setValues] = useState(initial);
  const [unlock, setUnlock] = useState<string[]>([]);
  const [provider, setProvider] = useState(
    ["local", "auto", "av"].includes(item.provider) ? "tmdb" : item.provider,
  );
  const [externalId, setId] = useState(single && item.provider === provider ? item.externalId : "");
  const [title, setTitle] = useState(item.series);
  const [year, setYear] = useState("");
  const [mediaType, setType] = useState(
    initial.mediaType ||
      (lib.kind === "movie" || (lib.kind === "documentary" && !item.season) ? "movie" : "tv"),
  );
  const [searching, setSearching] = useState(false);
  const [suggesting, setSuggesting] = useState(false);
  const [suggestion, setSuggestion] = useState<Hit>();
  const [matches, setMatches] = useState<Candidate[]>([]);
  const [message, setMessage] = useState<{ kind: "info" | "error"; text: string }>();
  const selectedId = suggestion?.id ?? externalId.trim();
  const changes = Object.keys(fields)
    .filter((k) => values[k] !== initial[k] && !unlock.includes(k))
    .map((key) => ({ key, value: values[key] }));
  async function search() {
    setSearching(true);
    resetMatches();
    try {
      const reply = await api.candidates({ provider, title, year, mediaType, libraryId: lib.id });
      setMatches(reply.matches);
      if (!reply.matches.length)
        setMessage({ kind: "info", text: "未找到候选，可直接填写来源 ID。" });
    } catch (e) {
      setMessage({ kind: "error", text: errorText(e) });
    } finally {
      setSearching(false);
    }
  }
  async function suggest() {
    resetMatches();
    if (year.trim() && !/^[1-9]\d{3}$/.test(year.trim())) {
      setMessage({ kind: "error", text: "请输入四位年份。" });
      return;
    }
    setSuggesting(true);
    try {
      const result = await call<{ match: Hit | null; notes: string[] }>(lib.id, "suggest", {
        item: {
          provider,
          query: title.trim(),
          kind: mediaType === "movie" ? "movie" : "series",
          year: year.trim() ? Number(year) : undefined,
          languages: [lib.language || "zh-CN"],
        },
      });
      if (result.match) {
        setSuggestion(result.match);
      } else {
        setMessage({
          kind: "info",
          text: result.notes.join(" ") || "AI 无法确定匹配，请补充年份或搜索候选。",
        });
      }
    } catch (e) {
      setMessage({ kind: "error", text: e instanceof Error ? e.message : errorText(e) });
    } finally {
      setSuggesting(false);
    }
  }
  function resetMatches() {
    setSuggestion(undefined);
    setMatches([]);
    setMessage(undefined);
  }
  const match = (id: string) =>
    act("match", { provider, externalId: id, fields: [{ key: "mediaType", value: mediaType }] });
  const groups: Record<string, string[]> = {
    基本资料: ["title", "original", "aliases", "date", "genres", "tags", "summary"],
    分集信息: [
      "series",
      "season",
      "episode",
      "episodeTitle",
      "seasonTitle",
      "episodeAirDate",
      "episodeSummary",
      "status",
      "ended",
    ],
    演职人员: ["actors", "directors", "voices", "characters", "companies", "distributors"],
    地区与评分: [
      "country",
      "language",
      "classification",
      "rating",
      "votes",
      "tmdbScore",
      "tmdbVotes",
      "bangumiScore",
      "bangumiVotes",
      "imdbScore",
      "imdbVotes",
    ],
    图片与来源: [
      "poster",
      "backdrop",
      "seasonPoster",
      "landscape",
      "logo",
      "still",
      "gallery",
      "bangumiId",
      "imdb",
      "wikidata",
      "groupId",
    ],
  };
  const visible = (k: string) =>
    !(lib.kind === "anime" && ["bangumiId", "groupId"].includes(k)) &&
    (!localOnly(lib.kind) ||
      ["title", "original", "aliases", "series", "summary", "genres", "tags", "date"].includes(k));
  return (
    <>
      {!localOnly(lib.kind) && (
        <Tabs.Panel value="match" className="matchPanel">
          <fieldset disabled={searching || suggesting}>
            <div className={single ? "matchSearch singleMatch" : "matchSearch"}>
              <Select
                label="来源"
                data={providers.slice(1)}
                value={provider}
                onChange={(next) => {
                  setProvider(next ?? "");
                  resetMatches();
                  setId("");
                }}
              />
              <Select
                label="类型"
                value={mediaType}
                data={[
                  { value: "movie", label: "电影" },
                  { value: "tv", label: "剧集" },
                ]}
                onChange={(next) => {
                  setType(next ?? "");
                  resetMatches();
                }}
              />
              <SearchField
                label="中文名或原名"
                value={title}
                disabled={searching || suggesting}
                onChange={(value) => {
                  setTitle(value);
                  resetMatches();
                }}
              />
              <TextInput
                className="matchYear"
                label="年份"
                value={year}
                onChange={(e) => {
                  setYear(e.target.value);
                  resetMatches();
                }}
              />

              <Button variant="light" onClick={search}>
                搜索候选
              </Button>
              {single && (
                <Button
                  loading={suggesting}
                  disabled={!title.trim() || !provider}
                  onClick={suggest}
                >
                  AI 补全
                </Button>
              )}
            </div>
            <div className="matchResults">
              {suggestion ? (
                <Notice>
                  AI 推荐《{suggestion.title}》
                  {suggestion.year ? "（" + suggestion.year + "）" : ""} · {provider.toUpperCase()}{" "}
                  {suggestion.id}。确认后点击「应用来源 ID」。
                </Notice>
              ) : suggesting ? (
                <Notice>AI 正在匹配片名和年份…</Notice>
              ) : message ? (
                <Notice kind={message.kind}>{message.text}</Notice>
              ) : (
                !matches.length && (
                  <Notice>{searching ? "检索中…" : "输入名称搜索，或在下方直接填写来源 ID"}</Notice>
                )
              )}
              {matches.map((c) => (
                <div className="matchResult" key={c.externalId}>
                  <span className="candidateArt" aria-hidden="true">
                    {c.title.slice(0, 2)}
                    {c.poster.startsWith("https://") && (
                      <img
                        src={c.poster}
                        referrerPolicy="no-referrer"
                        alt=""
                        onError={(e) => {
                          e.currentTarget.hidden = true;
                        }}
                      />
                    )}
                  </span>
                  <div>
                    <h3>
                      {c.title} <small>{c.year}</small>
                    </h3>
                    <p>
                      {[c.original, provider.toUpperCase() + " " + c.externalId]
                        .filter(Boolean)
                        .join(" · ")}
                    </p>
                    <p title={c.summary}>{c.summary}</p>
                    <Button onClick={() => match(c.externalId)}>使用此匹配</Button>
                  </div>
                </div>
              ))}
            </div>
            <div className="matchDirect">
              <TextInput
                label="直接指定来源 ID"
                value={suggestion?.id ?? externalId}
                onChange={(e) => {
                  setSuggestion(undefined);
                  setId(e.target.value);
                }}
              />
              <Button disabled={!selectedId} onClick={() => match(selectedId)}>
                应用来源 ID
              </Button>
            </div>
          </fieldset>
        </Tabs.Panel>
      )}
      {single && (
        <Tabs.Panel value="edit" className="metadataEditor">
          <div className="editorColumns">
            <FilterChips
              label="资料分组"
              value={section}
              onChange={setSection}
              options={Object.entries(groups)
                .filter(([, keys]) => keys.some(visible))
                .map(([name, keys]) => ({
                  value: name,
                  label: keys.some((k) => changes.some((f) => f.key === k) || unlock.includes(k))
                    ? name + " ·"
                    : name,
                }))}
            />
            <div className="editorFields" key={section}>
              {groups[section].filter(visible).map((k) => (
                <div
                  key={k}
                  className={
                    [
                      "title",
                      "original",
                      "summary",
                      "episodeSummary",
                      "series",
                      "gallery",
                      "aliases",
                      "tags",
                    ].includes(k)
                      ? "wide"
                      : undefined
                  }
                >
                  <Textarea
                    autosize
                    label={fields[k]}
                    minRows={k.endsWith("ummary") ? 4 : 1}
                    maxRows={8}
                    value={values[k] ?? ""}
                    disabled={unlock.includes(k)}
                    onChange={(e) => setValues({ ...values, [k]: e.target.value })}
                  />
                  {item.locked.includes(k) && (
                    <Checkbox
                      mt="xs"
                      label="解除锁定"
                      checked={unlock.includes(k)}
                      onChange={(e) =>
                        setUnlock(e.target.checked ? [...unlock, k] : unlock.filter((v) => v !== k))
                      }
                    />
                  )}
                </div>
              ))}
            </div>
          </div>
          <div className="editFooter">
            <span>
              {changes.length + unlock.length
                ? "已修改 " + (changes.length + unlock.length) + " 项"
                : "手动修改的字段会自动锁定，刷新资料时保留。"}
            </span>
            <Button
              disabled={!changes.length && !unlock.length}
              onClick={() => act("edit", { fields: changes, unlock })}
            >
              保存修改
            </Button>
          </div>
        </Tabs.Panel>
      )}
    </>
  );
}
