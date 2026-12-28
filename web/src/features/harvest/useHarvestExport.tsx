import { useState } from "react";
import { Input, SimpleGrid, Stack, TextInput } from "@mantine/core";
import { MultiChoice } from "../ui/MultiChoice";
import { CheckboxGroup } from "../ui/OptionGroup";
import { request } from "./model";

const parts = [
  { value: "metadata", label: "作品 JSON" },
  { value: "raw", label: "来源 JSON" },
  { value: "nfo", label: "NFO" },
  { value: "synopsis", label: "简介" },
  { value: "credits", label: "演职员" },
  { value: "ratings", label: "评分" },
  { value: "episodes", label: "分集" },
  { value: "poster", label: "海报" },
  { value: "backdrop", label: "背景" },
  { value: "stills", label: "剧照和截图" },
];
const roles = [
  { value: "actor", label: "演员" },
  { value: "director", label: "导演" },
  { value: "voice", label: "配音" },
  { value: "writer", label: "编剧" },
  { value: "crew", label: "其他幕后" },
];

export function useHarvestExport(libraryId: string) {
  const [flags, setFlags] = useState([
    "metadata",
    "raw",
    "nfo",
    "synopsis",
    "ratings",
    "episodes",
    "credits",
  ]);
  const [portraits, setPortraits] = useState<string[]>([]);
  const [prefix, setPrefix] = useState("");
  const [directory, setDirectory] = useState("{title} ({year})");
  function exportOptions() {
    return { ...Object.fromEntries(flags.map((f) => [f, true])), portraits, directory, prefix };
  }
  const exportIds = async (ids: string[]) => {
    const options = exportOptions();
    const response = await request(libraryId, "export", { ids, options, download: true });
    const { ticket } = await response.json();
    window.location.assign("/manage/harvest/download/" + encodeURIComponent(ticket));
  };
  const exports = (
    <details>
      <summary>导出内容与命名</summary>
      <Stack gap="sm">
        <div>
          <Input.Label labelElement="div">导出内容</Input.Label>
          <CheckboxGroup
            label="导出内容"
            options={parts}
            value={flags}
            onChange={setFlags}
            selectAll
          />
        </div>
        <SimpleGrid type="container" cols={{ base: 1, "42rem": 3 }}>
          <div>
            <Input.Label labelElement="div">人物头像</Input.Label>
            <MultiChoice
              label="人物头像"
              options={roles}
              value={portraits}
              onChange={setPortraits}
              placeholder="选择角色…"
            />
          </div>
          <TextInput
            label="作品目录"
            value={directory}
            onChange={(e) => setDirectory(e.target.value)}
          />
          <TextInput
            label="文件名前缀"
            value={prefix}
            onChange={(e) => setPrefix(e.target.value)}
          />
        </SimpleGrid>
        <small>
          {
            "支持 {title}、{year}、{id}、{type}、{row}。前缀含 {seasonFormat} 或 {episodeFormat} 时，勾选作品 JSON 和分集可单独导出分集 JSON，例如 {title} S{seasonFormat}E{episodeFormat}。图片需要从来源下载，失败清单见 files.json。"
          }
        </small>
      </Stack>
    </details>
  );
  return { exportIds, exportOptions, exports };
}
