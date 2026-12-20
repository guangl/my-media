import { useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { Button, Group, Select, NumberInput, Progress } from "@mantine/core";
import { Download } from "lucide-react";
import type { Library } from "../../gen/mymedia/v1/system_pb";

type Episode = {
  episode: number;
  title: string;
  date: string | null;
  summary: string;
  state: string;
  action: string | null;
};
type Season = {
  season: number;
  uncertain?: boolean;
  ignored: boolean;
  present: number;
  missing: number;
  unknown: number;
  details: Episode[];
};
type Work = {
  series: string;
  year: string;
  present: number;
  missing: number;
  muted: boolean;
  upcoming: string | null;
  seasons: Season[];
  related: { id: string; title: string; relation: string }[];
};

export function Inventory({ lib }: { lib: Library }) {
  const [mode, setMode] = useState("missing");
  const [pending, setPending] = useState(false);
  const [error, setError] = useState("");
  const endpoint = "/manage/episodes/" + lib.id;
  const data = useQuery({
    queryKey: ["episodes", lib.id],
    refetchInterval: 15000,
    queryFn: async ({ signal }) => {
      const res = await fetch(endpoint, { signal });
      if (!res.ok) throw new Error();
      return (await res.json()) as Work[];
    },
  });
  const works = (data.data ?? []).filter(
    (w) =>
      mode === "all" ||
      (mode === "related" && !w.muted && w.related.length > 0) ||
      (mode === "missing"
        ? w.missing > 0
        : (mode === "special" || mode === "season") &&
          w.seasons.some(
            (s) =>
              s.missing > 0 &&
              (mode === "special" ? s.season === 0 : s.season > 0 && s.present === 0),
          )),
  );
  async function change(work: Work, season: number, episode: number, action: string) {
    setPending(true);
    setError("");
    try {
      const res = await fetch(endpoint, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ series: work.series, year: work.year, season, episode, action }),
      });
      if (!res.ok) throw new Error();
      await data.refetch();
    } catch {
      setError("未能保存修正，请刷新后重试。");
    } finally {
      setPending(false);
    }
  }
  function download() {
    const rows =
      mode === "related"
        ? works.flatMap((w) =>
            w.related.map((r) => ({ series: w.series, year: w.year, provider: "bangumi", ...r })),
          )
        : works.flatMap((w) =>
            w.seasons.flatMap((s) =>
              s.details
                .filter(
                  (e) =>
                    e.state === "missing" &&
                    (mode !== "special" || s.season === 0) &&
                    (mode !== "season" || (!s.present && s.season > 0)),
                )
                .map((e) => ({ series: w.series, year: w.year, season: s.season, ...e })),
            ),
          );
    const url = URL.createObjectURL(
      new Blob([JSON.stringify(rows, null, 2)], { type: "application/json" }),
    );
    const link = document.createElement("a");
    link.href = url;
    link.download = lib.name + "-缺集.json";
    link.click();
    setTimeout(() => URL.revokeObjectURL(url), 1000);
  }
  return (
    <section className="inventoryPage">
      <div className="gapHead">
        <div>
          <h2>{lib.name} · 分集完整度</h2>
          <p>
            {works.length} 部作品　共缺 <b>{works.reduce((n, w) => n + w.missing, 0)}</b> 集
          </p>
        </div>
        <Group justify="space-between">
          <Select
            aria-label="缺失类型"
            value={mode}
            data={[
              { value: "missing", label: "全部缺集" },
              { value: "season", label: "缺整季" },
              { value: "special", label: "缺特别篇" },
              { value: "related", label: "待核对关联作品" },
              { value: "all", label: "全部作品与已忽略" },
            ]}
            onChange={(next) => setMode(next ?? "")}
          />
          <Button disabled={!works.length} leftSection={<Download size={16} />} onClick={download}>
            导出缺集清单
          </Button>
        </Group>
      </div>
      <details className="gapRules">
        <summary>缺集计算规则</summary>
        <p>
          关联作品按 Bangumi
          编号跨库核对，其他来源或未播作品可能仍需人工确认，不计入缺集率。未播出、日期未知且未收录、已忽略的分集不计入缺集。修正不修改源文件。
        </p>
      </details>
      {error && <p role="alert">{error}</p>}
      {data.isPending ? (
        <p>读取中…</p>
      ) : data.isError ? (
        <p>分集表读取失败。</p>
      ) : !works.length ? (
        <p>
          {data.data.length ? "当前没有匹配项。" : "暂无分集表，请检查资料来源并刷新作品资料。"}
        </p>
      ) : null}
      {works.map((w) => {
        const total = w.present + w.missing;
        const percent = total ? Math.round((w.present * 100) / total) : 0;
        return (
          <section key={JSON.stringify([w.series, w.year])} className="inventory gapCard">
            <Group justify="space-between">
              <strong>
                <b>{w.muted ? "已忽略" : w.missing ? "缺 " + w.missing + " 集" : "已收齐"}</b>{" "}
                {w.series} {w.year}
              </strong>
              <Button
                variant="subtle"
                disabled={pending}
                onClick={() => change(w, -1, 0, w.muted ? "reset" : "ignore")}
              >
                {w.muted ? "恢复核对" : "忽略作品"}
              </Button>
            </Group>
            {total > 0 && (
              <>
                <p>
                  已收录 {w.present} / {total} · {percent}%
                </p>
                <Progress value={percent} size={4} color="teal" />
                <div className="gapChips">
                  {w.seasons
                    .filter((s) => s.missing)
                    .map((s) => {
                      const missing = s.details.filter((e) => e.state === "missing");
                      return (
                        <span key={s.season}>
                          {s.season ? "第 " + s.season + " 季" : "特别篇"}　
                          {missing
                            .slice(0, 8)
                            .map((e) => "E" + String(e.episode).padStart(2, "0"))
                            .join(" · ")}
                          {s.missing > 8 ? " 等 " + s.missing + " 集" : ""}
                        </span>
                      );
                    })}
                </div>
              </>
            )}
            <details open={mode === "related"}>
              <summary>
                分季明细与修正　{w.seasons.length} 个分组
                {w.upcoming ? " · 下次播出 " + w.upcoming : ""}
              </summary>
              {!w.muted && w.related.length > 0 && (
                <details open={mode === "related"}>
                  <summary>未找到同编号的关联作品 · {w.related.length}</summary>
                  {w.related.map((r) => (
                    <p key={r.id}>
                      {r.relation} · {r.title}（Bangumi {r.id}）
                    </p>
                  ))}
                </details>
              )}

              {!w.muted &&
                w.seasons.map((s) => (
                  <details key={s.season}>
                    <summary>
                      <span>{s.season ? "第 " + s.season + " 季" : "特别篇"}</span>{" "}
                      <span>
                        {s.ignored
                          ? "已忽略"
                          : s.uncertain
                            ? "已收录 " + s.present + " 集 · 集表重复，待核实"
                            : s.present +
                              " / " +
                              (s.present + s.missing) +
                              "　缺 " +
                              s.missing +
                              " 集"}{" "}
                        {!s.uncertain && s.unknown > 0 && " · " + s.unknown + " 集待核实"}
                      </span>
                    </summary>
                    <Button
                      variant="subtle"
                      disabled={pending}
                      onClick={() => change(w, s.season, 0, s.ignored ? "reset" : "ignore")}
                    >
                      {s.ignored ? "恢复本季" : "忽略本季"}
                    </Button>
                    {!s.ignored &&
                      s.details.map((e) => (
                        <article key={e.episode}>
                          <strong>
                            第 {e.episode} 集　{e.title}
                          </strong>
                          　{e.date}{" "}
                          {e.state === "ignored"
                            ? "已忽略"
                            : e.state === "present"
                              ? "已收录"
                              : "缺失"}
                          {e.summary && <p>{e.summary}</p>}
                          <Group gap="xs">
                            {e.action ? (
                              <Button
                                disabled={pending}
                                variant="light"
                                onClick={() => change(w, s.season, e.episode, "reset")}
                              >
                                撤销修正
                              </Button>
                            ) : (
                              <>
                                <Button
                                  disabled={pending}
                                  variant="light"
                                  onClick={() => change(w, s.season, e.episode, "ignore")}
                                >
                                  忽略本集
                                </Button>
                                <Button
                                  disabled={pending}
                                  variant="default"
                                  onClick={() => change(w, s.season, e.episode, "present")}
                                >
                                  标记已收录
                                </Button>
                              </>
                            )}
                          </Group>
                        </article>
                      ))}
                  </details>
                ))}
              {!w.muted && (
                <details>
                  <summary>补录应有分集</summary>
                  <form
                    onSubmit={(e) => {
                      e.preventDefault();
                      const fields = new FormData(e.currentTarget);
                      void change(
                        w,
                        Number(fields.get("season")),
                        Number(fields.get("episode")),
                        "expected",
                      );
                    }}
                  >
                    <div className="episodeEntry">
                      <NumberInput
                        w={100}
                        label="季号"

                        name="season"
                        min={0}
                        max={65535}
                        defaultValue={1}
                        required
                        allowDecimal={false}
                      />
                      <NumberInput
                        w={90}
                        label="集号"
                        name="episode"
                        min={1}
                        max={65535}
                        required
                        allowDecimal={false}
                      />
                      <Button type="submit" variant="default" disabled={pending}>
                        补录应有分集
                      </Button>
                    </div>
                    <small>补录特别篇时，季号填 0。</small>
                  </form>
                </details>
              )}
            </details>
          </section>
        );
      })}
    </section>
  );
}
