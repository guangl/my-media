import { useState } from "react";
import { Checkbox, Group, Stack, TextInput } from "@mantine/core";
import { request } from "./model";

const parts = {
  metadata: "作品 JSON",
  raw: "来源 JSON",
  nfo: "NFO",
  synopsis: "简介",
  credits: "演职员",
  ratings: "评分",
  episodes: "分集",
  poster: "海报",
  backdrop: "背景",
  stills: "剧照和截图",
};
const roles = { actor: "演员", director: "导演", voice: "配音", writer: "编剧", crew: "其他幕后" };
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
    const response = await request(libraryId, "export", { ids, options });
    const link = document.createElement("a");
    link.download = "MyMedia.zip";
    link.href = URL.createObjectURL(await response.blob());
    link.click();
    setTimeout(() => URL.revokeObjectURL(link.href), 60000);
  };
  const choose = (values: string[], set: (v: string[]) => void, labels: Record<string, string>) => (
    <Group gap="sm">
      {Object.entries(labels).map(([id, title]) => (
        <Checkbox
          key={id}
          label={title}
          checked={values.includes(id)}
          onChange={(e) =>
            set(e.currentTarget.checked ? [...values, id] : values.filter((v) => v !== id))
          }
        />
      ))}
    </Group>
  );
  const exports = (
    <details>
      <summary>导出内容与命名</summary>
      <Stack gap="sm">
        {choose(flags, setFlags, parts)}
        <b>人物头像</b>
        {choose(portraits, setPortraits, roles)}
        <Group grow>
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
        </Group>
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
