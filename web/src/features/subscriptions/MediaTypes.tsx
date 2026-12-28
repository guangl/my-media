import { Paper, UnstyledButton } from "@mantine/core";
import { ArrowUpRight, LockKeyhole } from "lucide-react";
import { labels } from "./model";
import type { Kind } from "./model";

const hints: Partial<Record<Kind, string>> = {
  anime: "放送日历",
  movie: "按片名搜索",
  series: "按季订阅",
  av: "精确匹配",
};

const personHints: Partial<Record<Kind, string>> = {
  movie: "片名、导演或演员",
  series: "剧名或演员",
  av: "番号或女优",
};

const types = Object.keys(labels) as Kind[];

export function MediaTypes({
  kinds,
  people,
  choose,
}: {
  kinds: Kind[];
  people: boolean;
  choose: (k: Kind) => void;
}) {
  const available = types.filter((kind) => kinds.includes(kind));
  const unavailable = types.filter((kind) => kind !== "av" && !kinds.includes(kind));
  return (
    <Paper component="section" className="panel" withBorder>
      <h2>选择媒体类型</h2>
      <div className="subTypes">
        {available.map((kind) => {
          const Icon = kind === "av" ? LockKeyhole : ArrowUpRight;
          return (
            <UnstyledButton
              key={kind}
              type="button"
              aria-label={labels[kind]}
              data-kind={kind}
              onClick={() => choose(kind)}
            >
              {kind !== "av" && <img src={"/art/" + kind + ".svg"} alt="" />}
              <Icon size={28} strokeWidth={1.85} aria-hidden />
              <strong>{labels[kind]}</strong>
              <small>{(people && personHints[kind]) || hints[kind] || "搜索作品"}</small>
            </UnstyledButton>
          );
        })}
      </div>
      {!!unavailable.length && (
        <p className="subUnavailable">
          {unavailable.map((kind) => labels[kind]).join("、")}暂未接入
        </p>
      )}
    </Paper>
  );
}
