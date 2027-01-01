import { useMemo } from "react";
import { Group, Stack, UnstyledButton } from "@mantine/core";
import { useQuery } from "@tanstack/react-query";
import { EmptyState } from "../../ui/EmptyState";
import { Notice } from "../../ui/Notice";
import { Cover } from "../Cover";
import { subscriptionCover } from "../coverSource";
import { displayTitle, subscriptionNotices, subscriptionProgress } from "../model";
import type { Item, Snapshot } from "../model";
import { workSearchOptions } from "../queries";
import { weeklySchedule } from "./schedule";
import { useAirSchedule } from "./useAirSchedule";
import "./weekly.css";

export function Weekly({
  followed,
  shows,
  open,
}: {
  followed: Item[];
  shows: Snapshot["shows"];
  open: (id: string) => void;
}) {
  const schedule = useAirSchedule();
  const hasId = followed.some(
    ({ id }) => Number.isSafeInteger(shows[id]?.bgm) && shows[id].bgm > 0,
  );
  const calendar = useQuery({
    ...workSearchOptions("anime", "", schedule.date),
    enabled: hasId,
  });
  const days = useMemo(
    () => weeklySchedule(followed, shows, calendar.data ?? [], schedule.days),
    [followed, shows, calendar.data, schedule.days],
  );

  if (!followed.length) return <EmptyState>暂无追更中的番剧</EmptyState>;
  if (hasId && calendar.isPending) return <Notice>正在读取本周档期…</Notice>;
  return (
    <Stack gap="md">
      <p>
        {schedule.days[0].date} – {schedule.days[6].date} · 北京时间
        {" · "}按放送日历列出预计安排，实际播出可能调整。
      </p>
      {hasId && calendar.isError && (
        <Notice
          kind="warning"
          action={{
            label: "重试",
            onClick: () => void calendar.refetch(),
            disabled: calendar.isFetching,
          }}
        >
          {calendar.data
            ? "刷新失败，当前显示上次读取的档期。"
            : "周历加载失败，暂时无法确认本周档期。"}
        </Notice>
      )}
      {days.map(({ label, date, entries }) => (
        <div role="group" aria-label={label} key={label} className="weeklyDay">
          <Group gap="sm" mb="xs">
            <h3>{label}</h3>
            <span className="subCount">{entries.length} 部</span>
          </Group>
          <div className="subGrid">
            {entries.map(({ item, time }) => (
              <UnstyledButton
                key={item.id}
                type="button"
                className="subRow"
                data-kind={item.kind}
                data-state={item.status}
                onClick={() => open(item.id)}
              >
                <Cover image={subscriptionCover(item)} kind={item.kind} />
                <span className="subInfo">
                  <span className="subMeta">
                    {date &&
                      (time ? (
                        <time dateTime={date + "T" + time + "+08:00"}>{time}</time>
                      ) : (
                        "时间待定"
                      ))}
                    <span className="subState" data-state={item.status}>
                      {item.status}
                    </span>
                  </span>
                  <strong>{displayTitle(item.title)}</strong>
                  <span className="subMeta">
                    {item.progress === "—" ? "等待检查" : subscriptionProgress(item)}
                  </span>
                  {subscriptionNotices(item).map((message, index) => (
                    <span className="subReason" key={index}>
                      {message}
                    </span>
                  ))}
                </span>
              </UnstyledButton>
            ))}
          </div>
        </div>
      ))}
    </Stack>
  );
}
