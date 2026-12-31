import { Select, SimpleGrid } from "@mantine/core";
import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { readJson } from "../../api/management";
import type { Ref, Report } from "./comparison";

const defaults = { device: "Mac", maxHeight: "0", maxMbps: "0", codecs: "" };
type Conditions = typeof defaults;

export function useVersions(library: string, item: Ref, enabled: boolean) {
  const [conditions, setConditions] = useState(defaults);
  const query = useQuery({
    queryKey: ["versions", library, item.id, item.revision, conditions],
    enabled,
    queryFn: ({ signal }) =>
      readJson<Report>(
        "/manage/versions/" + library + "?" + new URLSearchParams({ item: item.id, ...conditions }),
        { signal },
      ),
  });
  return { conditions, setConditions, query };
}

export function VersionConditions({
  conditions,
  onChange,
}: {
  conditions: Conditions;
  onChange: (value: Conditions) => void;
}) {
  return (
    <SimpleGrid type="container" cols={{ base: 1, "17rem": 2, "44rem": 4 }} spacing="sm">
      <Select
        label="播放设备"
        value={conditions.device}
        onChange={(next) => onChange({ ...conditions, device: next ?? defaults.device })}
        data={["Mac", "iPhone"]}
      />
      <Select
        label="最高分辨率"
        value={conditions.maxHeight}
        onChange={(next) => onChange({ ...conditions, maxHeight: next ?? "0" })}
        data={[
          { value: "0", label: "不限" },
          ...["720", "1080", "2160"].map((v) => ({ value: v, label: v + "p" })),
        ]}
      />
      <Select
        label="可用带宽"
        value={conditions.maxMbps}
        onChange={(next) => onChange({ ...conditions, maxMbps: next ?? "0" })}
        data={[
          { value: "0", label: "不限" },
          ...["5", "10", "25", "50", "100"].map((v) => ({ value: v, label: v + " Mbps" })),
        ]}
      />
      <Select
        label="支持编码"
        value={conditions.codecs}
        onChange={(next) => onChange({ ...conditions, codecs: next ?? "" })}
        data={[
          { value: "", label: "不限" },
          { value: "h264,hevc", label: "H.264 / HEVC" },
          { value: "h264", label: "H.264" },
        ]}
      />
    </SimpleGrid>
  );
}
