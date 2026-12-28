import { Button, Text } from "@mantine/core";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { ArrowUpCircle } from "lucide-react";
import { subscriptionRequest } from "../../api/client";

export function UpgradeButton({ itemId }: { itemId: string }) {
  const client = useQueryClient();
  const task = useMutation({
    gcTime: 0,
    mutationFn: () => subscriptionRequest("quality", { itemId, op: "upgrade" }),
    onSuccess: () => client.invalidateQueries({ queryKey: ["subscriptions"] }),
  });
  return (
    <>
      <Button
        variant="light"
        loading={task.isPending}
        disabled={task.isSuccess}
        leftSection={<ArrowUpCircle size={16} />}
        onClick={() => task.mutate()}
        title="自动选择更优版本，核验后替换并保留观看进度"
      >
        {task.isSuccess ? "已加入下载任务" : "升级画质"}
      </Button>
      {task.error && (
        <Text size="sm" c="red" role="alert">
          {task.error.message}
        </Text>
      )}
    </>
  );
}
