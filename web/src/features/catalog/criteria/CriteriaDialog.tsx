import { Button, Group, Select, SimpleGrid, Stack, Text } from "@mantine/core";
import { useState } from "react";
import { fields, updateCriterion } from "./model";
import type { Criteria } from "./model";

export function CriteriaDialog({
  initial,
  apply,
}: {
  initial: Criteria;
  apply: (next: Criteria) => void;
}) {
  const [draft, setDraft] = useState(initial);
  return (
    <Stack>
      <Text size="sm" c="var(--muted)">
        仅保留同时符合所有条件的文件。作品列表只显示至少有一个匹配文件的作品。
      </Text>
      <SimpleGrid cols={{ base: 1, xs: 2 }} spacing="sm">
        {fields.map(({ key, label, values }) => (
          <Select
            key={key}
            label={label}
            value={draft[key] ?? ""}
            data={[
              { value: "", label: "不限" },
              ...Object.entries(values).map(([value, name]) => ({ value, label: name })),
            ]}
            onChange={(value) => setDraft(updateCriterion(draft, key, value))}
          />
        ))}
      </SimpleGrid>
      <Group justify="space-between">
        <Button variant="subtle" disabled={!Object.keys(draft).length} onClick={() => setDraft({})}>
          重置条件
        </Button>
        <Button onClick={() => apply(draft)}>应用筛选</Button>
      </Group>
    </Stack>
  );
}
