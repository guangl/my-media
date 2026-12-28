import { useQuery } from "@tanstack/react-query";
import { Group, Stack, Text } from "@mantine/core";
import { EmptyState } from "../ui/EmptyState";
import { Notice } from "../ui/Notice";
import { subscriptionOptions } from "./queries";

export function SubscriptionEvents() {
  const query = useQuery({ ...subscriptionOptions, refetchInterval: 30000 });
  const data = query.data;
  return (
    <Stack style={{ overflowWrap: "anywhere" }}>
      <h1>订阅运行记录</h1>
      {query.isError ? (
        <Notice
          kind="error"
          action={{
            label: "重新连接",
            onClick: () => void query.refetch(),
            disabled: query.isFetching,
          }}
        >
          {query.error.message}
        </Notice>
      ) : (
        !data && <Notice>正在读取订阅运行记录…</Notice>
      )}
      {data &&
        (data.events.length ? (
          <section className="panel">
            {data.events.map((event, i) => (
              <Group key={i} className="line" wrap="nowrap" align="start">
                <Text size="sm" c="dimmed" style={{ whiteSpace: "nowrap" }}>
                  {new Date(event.at * 1000).toLocaleString("zh-CN", {
                    month: "numeric",
                    day: "numeric",
                    hour: "2-digit",
                    minute: "2-digit",
                  })}
                </Text>
                <Text size="sm" flex={1}>
                  {event.text}
                </Text>
              </Group>
            ))}
          </section>
        ) : (
          <EmptyState>暂无订阅运行记录</EmptyState>
        ))}
    </Stack>
  );
}
