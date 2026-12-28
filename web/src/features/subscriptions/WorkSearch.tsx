import { useCallback, useEffect, useMemo, useState } from "react";
import { Button, Group, Paper, SimpleGrid, Stack, UnstyledButton } from "@mantine/core";
import { useMutation, useQuery } from "@tanstack/react-query";
import { CalendarDays, LayoutGrid, List as ListIcon } from "lucide-react";
import { subscriptionRequest } from "../../api/client";
import { ChoiceGroup } from "../ui/ChoiceGroup";
import { EmptyState } from "../ui/EmptyState";
import { Notice } from "../ui/Notice";
import { SearchField } from "../ui/SearchField";
import { StepSelect } from "../common/StepSelect";
import { AirProgress } from "./AirProgress";
import { ConfirmWork } from "./WorkDetails";
import { SearchResult } from "./SearchResult";
import { labels, airSchedule, quarterTitle, indexSubscriptions, groupByWeekday } from "./model";
import type { Kind, Show, Snapshot, VideoKind } from "./model";

export function WorkSearch({
  kind,
  data,
  refresh,
}: {
  kind: Exclude<Kind, VideoKind>;
  data: Snapshot;
  refresh: () => Promise<unknown>;
}) {
  const [checking, setChecking] = useState<Show>();
  const [day, setDay] = useState(0);
  const [now, setNow] = useState(Date.now);
  const [offset, setOffset] = useState(0);
  const [wall, setWall] = useState(false);
  const schedule = useMemo(() => airSchedule(now), [now]);
  useEffect(() => {
    const id = setInterval(() => {
      const current = Date.now();
      setNow((last) => (Math.floor(last / 60000) === Math.floor(current / 60000) ? last : current));
    }, 15000);
    return () => clearInterval(id);
  }, []);
  function chooseSeason(n: number) {
    setOffset(n);
    setDay(0);
  }
  const season = schedule.quarter + offset;
  const selected = schedule.days[day];

  const [input, setInput] = useState("");
  const [q, setQ] = useState("");
  const calendar = kind === "anime" && !q;
  const grid = calendar && (wall || offset !== 0);
  const timed = calendar && !wall;
  const results = useQuery({
    queryKey: ["subscription-search", kind, q, grid ? season : timed ? schedule.date : null],
    queryFn: async () => {
      const rows = await subscriptionRequest<Show[]>("discover", {
        kind,
        q,
        ...(grid ? { season } : {}),
      });
      return rows.filter((show) => !show.kind || show.kind === kind);
    },
    enabled: calendar || !!q,
    staleTime: 300000,
  });
  const subscriptions = useMemo(() => indexSubscriptions(data.shows, kind), [data.shows, kind]);
  const weekdays = useMemo(
    () => groupByWeekday(timed && results.data ? results.data : []),
    [timed, results.data],
  );
  const subscribe = useMutation({
    mutationFn: ({ show, key }: { show: Show; key?: string }) =>
      key ? subscriptionRequest("delete", { key }) : subscriptionRequest("save", { show }),
    onSuccess: async () => {
      await refresh();
    },
  });
  const { mutate } = subscribe;
  const toggle = useCallback(
    (show: Show) => {
      const key = subscriptions.get(show.bgm)?.id;
      if (!key && data.canPrepare && kind === "anime") setChecking(show);
      else mutate({ show, key });
    },
    [mutate, subscriptions, data.canPrepare, kind],
  );
  const rows = timed && results.data ? (weekdays.get(selected.weekday) ?? []) : results.data;
  const playing = rows ?? [];
  const next = timed
    ? playing.find((s) => s.airTime && (day !== 0 || s.airTime > schedule.clock))
    : undefined;
  const existingNext = next && subscriptions.has(next.bgm);
  const seasons = ["上一季", "当季", "下一季"];

  return (
    <Paper
      component="section"
      className={kind === "anime" ? "airCalendar" : "panel"}
      withBorder={kind !== "anime"}
    >
      <Stack gap="sm">
        <form
          onSubmit={(e) => {
            e.preventDefault();
            setQ(input.trim());
          }}
        >
          <Group gap="xs" wrap="nowrap">
            <SearchField
              flex={1}
              aria-label="作品名称"
              placeholder={"搜索" + labels[kind]}
              value={input}
              onChange={(value) => {
                setInput(value);
                if (!value.trim()) setQ("");
              }}
            />
            <Button type="submit">搜索</Button>
          </Group>
        </form>
        <div className="airToolbar">
          <div className="airHeading">
            <h2>
              {calendar
                ? wall
                  ? "季度新番"
                  : day === 0 && !offset
                    ? "今日放送"
                    : "放送安排"
                : "搜索结果"}
            </h2>
            {calendar && (
              <span>
                {timed && (offset ? "" : selected.date + " ") + selected.label + " · "}
                {results.data ? playing.length + " 部" : "加载中"}
              </span>
            )}
          </div>
          {calendar ? (
            <div className="airTools">
              <StepSelect
                label="选择季度"
                previousLabel="上一季"
                nextLabel="下一季"
                index={offset + 1}
                options={seasons.map(
                  (name, i) => quarterTitle(schedule.quarter + i - 1) + " · " + name,
                )}
                onChange={(index) => chooseSeason(index - 1)}
              />
              <ChoiceGroup
                label="日历视图"
                value={wall ? "wall" : "schedule"}
                onChange={(v) => setWall(v === "wall")}
                options={[
                  { value: "schedule", label: "时间表", icon: ListIcon },
                  { value: "wall", label: "海报墙", icon: LayoutGrid },
                ]}
              />
            </div>
          ) : (
            <Button
              variant="subtle"
              size="compact-sm"
              onClick={() => {
                setInput("");
                setQ("");
              }}
            >
              返回日历
            </Button>
          )}
        </div>
        {timed && (
          <>
            <div className="subDays">
              {schedule.days.map((d, i) => (
                <UnstyledButton
                  type="button"
                  key={d.date}
                  aria-label={d.label}
                  title={offset ? d.label : d.date + " " + d.label}
                  aria-pressed={day === i}
                  onClick={() => setDay(i)}
                >
                  {!offset && <strong>{d.date.slice(3)}</strong>}
                  <span>{i === 0 && !offset ? "今天" : d.label}</span>
                  {!!results.data?.length && (
                    <small>
                      {weekdays.has(d.weekday) ? weekdays.get(d.weekday)?.length + " 部" : "—"}
                    </small>
                  )}
                </UnstyledButton>
              ))}
            </div>
            {offset === 0 && playing.length > 0 && (
              <AirProgress
                rows={playing}
                clock={schedule.clock}
                today={day === 0}
                label={day === 0 ? "今天" : selected.label}
                next={next}
                action={
                  next && (
                    <Button
                      variant="light"
                      size="compact-sm"
                      disabled={subscribe.isPending}
                      onClick={() => toggle(next)}
                    >
                      {existingNext ? "取消订阅" : "订阅"}
                    </Button>
                  )
                }
              />
            )}
          </>
        )}
        {results.isFetching && <Notice>正在加载…</Notice>}
        {results.error && <Notice kind="error">{results.error.message}</Notice>}
        {subscribe.error && <Notice kind="error">{subscribe.error.message}</Notice>}
        {rows?.length === 0 &&
          !results.isFetching &&
          (calendar ? (
            <EmptyState icon={CalendarDays}>
              <Stack align="center" gap="xs">
                {wall ? "本季暂无番剧" : "当天暂无放送安排"}
                {!wall && (
                  <Button variant="light" onClick={() => setWall(true)}>
                    查看季度海报墙
                  </Button>
                )}
              </Stack>
            </EmptyState>
          ) : (
            <Notice>没有匹配的作品</Notice>
          ))}
        {rows && (
          <SimpleGrid
            className={calendar ? "airGrid" : undefined}
            cols={{ base: 1, sm: 2, lg: 3 }}
            spacing="xs"
          >
            {rows.map((show) => (
              <SearchResult
                key={show.bgm}
                show={show}
                kind={kind}
                wall={wall}
                clock={timed && !offset && day === 0 ? schedule.clock : undefined}
                calendar={calendar}
                existing={subscriptions.get(show.bgm)?.show}
                pending={subscribe.isPending}
                busy={subscribe.isPending && subscribe.variables.show.bgm === show.bgm}
                toggle={toggle}
              />
            ))}
          </SimpleGrid>
        )}
      </Stack>
      {checking && (
        <ConfirmWork
          show={checking}
          close={() => setChecking(undefined)}
          confirm={() => mutate({ show: checking })}
        />
      )}
    </Paper>
  );
}
