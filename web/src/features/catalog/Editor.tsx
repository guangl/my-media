import { Button, Checkbox, Group, Select, Stack, Textarea, TextInput } from "@mantine/core";
import { useState } from "react";
import { api } from "../../api/client";
import { providers, fields, localOnly } from "./options";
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
  const initial: Record<string, string> = {
    ...Object.fromEntries(item.fields.map((f) => [f.key, f.value])),
    series: item.series,
    season: item.season,
    episode: item.episode,
  };
  const [values, setValues] = useState(initial);
  const [unlock, setUnlock] = useState<string[]>([]);
  const [provider, setProvider] = useState(
    ["local", "auto"].includes(item.provider) ? "tmdb" : item.provider,
  );
  const [externalId, setId] = useState(single ? item.externalId : "");
  const [title, setTitle] = useState(item.series);
  const [year, setYear] = useState("");
  const [mediaType, setType] = useState(
    initial.mediaType ||
      (lib.kind === "movie" || (lib.kind === "documentary" && !item.season) ? "movie" : "tv"),
  );
  const [searching, setSearching] = useState(false);
  const [matches, setMatches] = useState<Candidate[]>([]);
  const [message, setMessage] = useState("");
  const changes = Object.keys(fields)
    .filter((k) => values[k] !== initial[k] && !unlock.includes(k))
    .map((key) => ({ key, value: values[key] }));
  async function search() {
    setSearching(true);
    setMessage("检索中…");
    setMatches([]);
    try {
      const reply = await api.candidates({ provider, title, year, mediaType, libraryId: lib.id });
      setMatches(reply.matches);
      setMessage(reply.matches.length ? "" : "未找到候选，可直接填写来源 ID。");
    } catch (e) {
      setMessage(errorText(e));
    } finally {
      setSearching(false);
    }
  }
  const match = (id: string) =>
    act("match", { provider, externalId: id, fields: [{ key: "mediaType", value: mediaType }] });
  return (
    <>
      {single && !localOnly(lib.kind) && item.chineseSubtitles && (
        <details>
          <summary>
            中文字幕 ·{" "}
            {
              (
                {
                  track: "可切换",
                  hard: "仅硬字幕",
                  missing: "确认缺中文",
                  unknown: "待核实",
                } as Record<string, string>
              )[item.chineseSubtitles]
            }
          </summary>
          <p>请核对画面及字幕轨。标记后可在「字幕补全」中处理本片，换片后重新核实。</p>
          <Group>
            {item.chineseSubtitles !== "track" && (
              <>
                <Button variant="light" onClick={() => act("captionHard", {})}>
                  确认仅有中文硬字幕
                </Button>
                <Button variant="light" onClick={() => act("captionMissing", {})}>
                  确认缺中文
                </Button>
              </>
            )}
            <Button variant="default" onClick={() => act("captionReset", {})}>
              清除人工标记
            </Button>
          </Group>
        </details>
      )}
      {item.provider === "av" || item.path.startsWith("/media/.private-video/") ? (
        <section>
          <h3>番号匹配</h3>
          <p>
            {item.externalId || "自动识别番号"} · {item.reason}
          </p>
          <p>按文件名或上级目录提取番号，仅用番号查询 R18.dev、JAVDatabase 和 JavDB。</p>
        </section>
      ) : (
        !localOnly(lib.kind) && (
          <details>
            <summary>搜索候选与纠正匹配</summary>
            <fieldset disabled={searching}>
              <Stack mt="md">
                <div className="pair">
                  <Select
                    label="来源"
                    data={providers.slice(1)}
                    value={provider}
                    onChange={(next) => {
                      setProvider(next ?? "");
                      setMatches([]);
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
                      setMatches([]);
                    }}
                  />
                  <TextInput
                    label="中文名或原名"
                    value={title}
                    onChange={(e) => setTitle(e.target.value)}
                  />
                  <TextInput label="年份" value={year} onChange={(e) => setYear(e.target.value)} />
                </div>
                <Group>
                  <Button variant="light" onClick={search}>
                    搜索候选
                  </Button>
                  {message}
                </Group>
                {matches.map((c) => (
                  <div className="line" key={c.externalId}>
                    {c.poster.startsWith("https://") && (
                      <img
                        className="poster"
                        src={c.poster}
                        referrerPolicy="no-referrer"
                        alt="候选海报"
                      />
                    )}
                    <div>
                      <h2>
                        {c.title} {c.year}
                      </h2>
                      <p>
                        {c.original} · {c.externalId}
                      </p>
                      <p>{c.summary.slice(0, 180)}</p>
                      <Button color="cyan" onClick={() => match(c.externalId)}>
                        使用此匹配
                      </Button>
                    </div>
                  </div>
                ))}
                <TextInput
                  label="直接指定来源 ID"
                  value={externalId}
                  onChange={(e) => setId(e.target.value)}
                  description="所选文件将共用此来源。不同季可分别绑定 Bangumi 条目。"
                />
                <Button disabled={!externalId.trim()} onClick={() => match(externalId.trim())}>
                  应用来源 ID
                </Button>
              </Stack>
            </fieldset>
          </details>
        )
      )}
      {single && (
        <details>
          <summary>编辑资料与锁定字段</summary>
          <p>修改后自动锁定，重刮时保留。解除锁定后可再次从来源刷新。</p>
          <div className="pair">
            {Object.entries(fields)
              .filter(
                ([k]) =>
                  !localOnly(lib.kind) ||
                  [
                    "title",
                    "original",
                    "aliases",
                    "series",
                    "summary",
                    "genres",
                    "tags",
                    "date",
                  ].includes(k),
              )
              .map(([k, label]) => (
                <div
                  key={k}
                  className={
                    ["summary", "episodeSummary", "series"].includes(k) ? "wide" : undefined
                  }
                >
                  <Textarea
                    autosize
                    label={label}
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
          <div className="save">
            <Button
              color="cyan"
              disabled={!changes.length && !unlock.length}
              onClick={() => act("edit", { fields: changes, unlock })}
            >
              保存修改
            </Button>
          </div>
        </details>
      )}
      {single && item.nextRefresh && (
        <p>下次刷新 · {new Date(item.nextRefresh).toLocaleString("zh-CN")}</p>
      )}
    </>
  );
}
