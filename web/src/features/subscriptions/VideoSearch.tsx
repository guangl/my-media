import { useMemo, useState } from "react";
import { Button, Paper, Stack, Text } from "@mantine/core";
import { subscriptionRequest } from "../../api/client";
import { Notice } from "../ui/Notice";
import { NumberStepper } from "../ui/NumberStepper";
import { SearchField } from "../ui/SearchField";
import { ConfirmWork } from "./WorkDetails";
import { Cover } from "./Cover";
import { indexSubscriptions, labels } from "./model";
import type { Role, Show, Snapshot, VideoKind } from "./model";
import { PersonSearch, SearchModes } from "./people/PersonSearch";
import { validSeason, videoDetails, videoMatches, videoQuery } from "./videoDiscovery";
import "./videoSearch.css";

type Props = {
  kind: VideoKind;
  data: Snapshot;
  busy: boolean;
  send: (action: string, body: unknown) => Promise<void>;
};

export function VideoSearch(props: Props) {
  const { kind, data, busy, send } = props;
  const [role, setRole] = useState<Role | null>(null);
  return (
    <Paper component="section" className="panel" withBorder>
      <Stack gap="md">
        {data.people && <SearchModes kind={kind} role={role} busy={busy} select={setRole} />}
        {data.people && role ? (
          <PersonSearch
            key={role}
            kind={kind}
            role={role}
            people={data.people}
            canPrepare={data.canPrepare}
            source={data.sources?.[kind]?.split(" · ")[0]}
            busy={busy}
            send={send}
          >
            {(results) => <VideoResults {...props} results={results} credits />}
          </PersonSearch>
        ) : (
          <TitleSearch {...props} />
        )}
      </Stack>
    </Paper>
  );
}

function TitleSearch(props: Props) {
  const { kind, data, busy } = props;
  const [input, setInput] = useState("");
  const [season, setSeason] = useState("1");
  const [searching, setSearching] = useState(false);
  const [results, setResults] = useState<ReturnType<typeof videoMatches>>();
  const [error, setError] = useState("");
  const query = videoQuery(kind, input, Number(season));
  const invalidSeason = season !== "" && !validSeason(Number(season));

  function reset() {
    setResults(undefined);
    setError("");
  }

  // Keep private identifiers out of query keys and never rediscover on focus or reconnect.
  async function search() {
    if (!query || searching || busy) return;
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

  return (
    <>
      <form
        className="subVideoForm"
        data-series={kind === "series"}
        autoComplete="off"
        onSubmit={(event) => {
          event.preventDefault();
          void search();
        }}
      >
        <SearchField
          label={kind === "av" ? "番号" : "作品名称"}
          placeholder={kind === "av" ? "例如 ABC-123" : "搜索" + labels[kind]}
          autoCorrect="off"
          autoComplete="off"
          spellCheck={false}
          disabled={searching || busy}
          value={input}
          onChange={(value) => {
            setInput(value);
            reset();
          }}
        />
        {kind === "series" && (
          <NumberStepper
            label="季号"
            min={1}
            max={999}
            error={invalidSeason}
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
      {kind === "series" && invalidSeason && (
        <Notice kind="error">季号须为 1 到 999 的整数。</Notice>
      )}
      {data.sources?.[kind] && (
        <Text size="sm" c="var(--muted)">
          {data.sources[kind]}
        </Text>
      )}
      {kind === "av" && (
        <Text size="sm" c="var(--muted)">
          {data.canPrepare
            ? "搜索后按番号向 R18.dev、JAVDatabase 和 JavDB 核对作品资料。"
            : "按完整番号精确匹配。"}
          能访问服务器的用户都可以查看订阅，请在可信网络中管理。
        </Text>
      )}
      {error && <Notice kind="error">{error}</Notice>}
      {searching && <Notice>正在查找…</Notice>}
      {results && !results.length && <Notice>没有匹配的作品</Notice>}
      {!!results?.length && <h2 aria-live="polite">搜索结果</h2>}
      {!!results?.length && <VideoResults {...props} results={results} />}
    </>
  );
}

function VideoResults({
  kind,
  data,
  busy,
  send,
  results,
  credits = false,
}: Props & { credits?: boolean; results: ReturnType<typeof videoMatches> }) {
  const [saving, setSaving] = useState<string | number>();
  const [checking, setChecking] = useState<Show | undefined>(() =>
    !credits && data.canPrepare && kind === "av" && results.length === 1
      ? results[0].show
      : undefined,
  );
  const subscriptions = useMemo(() => indexSubscriptions(data.shows, kind), [data.shows, kind]);
  function save(show: Show, key: string | number, seasons?: number[]) {
    setSaving(key);
    const item = show.credit
      ? { kind: show.kind, ref: show.ref, title: show.title, releaseDate: show.releaseDate }
      : show;
    void send(seasons ? "saveSeasons" : "save", { show: item, seasons }).finally(() =>
      setSaving(undefined),
    );
  }
  const checked = results.find((row) => row.show === checking);
  return (
    <div className="subVideoResults">
      {checked && (
        <ConfirmWork
          show={checked.show}
          savedSeasons={Object.values(data.shows)
            .filter((s) => s.kind === "series" && s.ref === checked.show.ref)
            .map((s) => s.season)}
          subscribeAll={
            !busy && kind === "series"
              ? (seasons) => save(checked.show, checked.key, seasons)
              : undefined
          }
          close={() => setChecking(undefined)}
          confirm={
            subscriptions.has(checked.key) || busy
              ? undefined
              : () => save(checked.show, checked.key)
          }
        />
      )}
      {results.map(({ key, show }) => {
        const saved = subscriptions.get(key);
        const action = saved ? "取消订阅" : "订阅";
        const details = videoDetails(show, saved?.show.enabled === false);
        return (
          <div className="subVideoRow" data-credit={!!show.credit || undefined} key={key}>
            <div className="subWork">
              <Cover kind={kind} image={show.image} />
              <span>
                <strong title={show.credit?.title || show.title}>
                  {show.credit?.title || show.title}
                </strong>
                {show.credit?.title && show.credit.title !== show.title && (
                  <small>{show.title}</small>
                )}
                {details && <small>{details}</small>}
              </span>
            </div>
            {saved && data.canPrepare && (
              <Button size="compact-sm" variant="subtle" onClick={() => setChecking(show)}>
                查看资料
              </Button>
            )}
            <Button
              variant={saved ? "subtle" : "light"}
              aria-label={action + " " + show.title}
              aria-description={details || undefined}
              disabled={busy}
              loading={busy && saving === key}
              onClick={() => {
                if (!saved) {
                  if (data.canPrepare) setChecking(show);
                  else save(show, key);
                  return;
                }
                setSaving(key);
                void send("delete", { key: saved.id }).finally(() => setSaving(undefined));
              }}
            >
              {!saved && data.canPrepare ? "核对并订阅" : action}
            </Button>
          </div>
        );
      })}
    </div>
  );
}
