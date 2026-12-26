import { useMemo, useState } from "react";
import { Alert, Button, NumberInput, Paper, Stack, Text, TextInput } from "@mantine/core";
import { Search } from "lucide-react";
import { subscriptionRequest } from "../../api/client";
import { Cover } from "./Cover";
import { indexSubscriptions, labels } from "./model";
import type { Show, Snapshot, VideoKind } from "./model";
import { validSeason, videoDetails, videoMatches, videoQuery } from "./videoDiscovery";
import "./videoSearch.css";

type Props = {
  kind: VideoKind;
  data: Snapshot;
  busy: boolean;
  send: (action: string, body: unknown) => void;
};

export function VideoSearch({ kind, data, busy, send }: Props) {
  const [input, setInput] = useState("");
  const [season, setSeason] = useState<number | string>(1);
  const [searching, setSearching] = useState(false);
  const [results, setResults] = useState<ReturnType<typeof videoMatches>>();
  const [error, setError] = useState("");
  const [saving, setSaving] = useState<string | number>();
  const query = videoQuery(kind, input, season);
  const subscriptions = useMemo(() => indexSubscriptions(data.shows, kind), [data.shows, kind]);
  const available = data.kinds.includes(kind);

  function reset() {
    setResults(undefined);
    setError("");
  }

  // Keep private identifiers out of query keys and never rediscover on focus or reconnect.
  async function search() {
    if (!available || !query || searching || busy) return;
    reset();
    setSearching(true);
    try {
      const shows = await subscriptionRequest<Show[]>("discover", query);
      setResults(videoMatches(query, shows));
    } catch (e) {
      setError(e instanceof Error ? e.message : "无法查询作品，请稍后重试");
    } finally {
      setSearching(false);
    }
  }

  if (!available) return <Alert>订阅服务已停用此类型，请返回重新选择。</Alert>;
  return (
    <Paper component="section" className="panel" withBorder>
      <Stack gap="md">
        <form
          className="subVideoForm"
          data-series={kind === "series"}
          autoComplete="off"
          onSubmit={(event) => {
            event.preventDefault();
            void search();
          }}
        >
          <TextInput
            label={kind === "av" ? "番号" : "作品名称"}
            placeholder={kind === "av" ? "例如 ABC-123" : "搜索" + labels[kind]}
            leftSection={<Search size={16} aria-hidden />}
            autoCorrect="off"
            autoComplete="off"
            spellCheck={false}
            disabled={searching || busy}
            value={input}
            onChange={(event) => {
              setInput(event.currentTarget.value);
              reset();
            }}
          />
          {kind === "series" && (
            <NumberInput
              label="季号"
              min={1}
              max={999}
              clampBehavior="none"
              error={season !== "" && !validSeason(season)}
              disabled={searching || busy}
              value={season}
              onChange={(value) => {
                setSeason(value);
                reset();
              }}
            />
          )}
          <Button type="submit" loading={searching} disabled={!query || busy}>
            搜索
          </Button>
        </form>
        {kind === "series" && season !== "" && !validSeason(season) && (
          <Text size="sm" c="red" role="alert">
            季号须为 1 到 999 的整数。
          </Text>
        )}
        {data.sources?.[kind] && (
          <Text size="sm" c="var(--muted)">
            {data.sources[kind]}
          </Text>
        )}
        {kind === "av" && (
          <Text size="sm" c="var(--muted)">
            按完整番号精确匹配。能访问服务器的用户都可以查看订阅，请在可信网络中管理。
          </Text>
        )}
        {error && <Alert color="red">{error}</Alert>}
        {(searching || results) && (
          <div role="status">
            {searching && <Text c="var(--muted)">正在查找…</Text>}
            {results &&
              (results.length ? <h2>搜索结果</h2> : <Text c="var(--muted)">没有匹配的作品</Text>)}
          </div>
        )}
        {!!results?.length && (
          <div className="subVideoResults">
            {results.map(({ key, show }) => {
              const saved = subscriptions.get(key);
              const action = saved ? "取消订阅" : "订阅";
              const details = videoDetails(show, saved?.show.enabled === false);
              return (
                <div className="subVideoRow" key={key}>
                  <div className="subWork">
                    <Cover kind={kind} image={show.image} />
                    <span>
                      <strong title={show.title}>{show.title}</strong>
                      {details && <small>{details}</small>}
                    </span>
                  </div>
                  <Button
                    variant={saved ? "subtle" : "light"}
                    aria-label={action + " " + show.title}
                    aria-description={details || undefined}
                    disabled={busy}
                    loading={busy && saving === key}
                    onClick={() => {
                      setSaving(key);
                      if (saved) send("delete", { key: saved.id });
                      else send("save", { show });
                    }}
                  >
                    {action}
                  </Button>
                </div>
              );
            })}
          </div>
        )}
      </Stack>
    </Paper>
  );
}
