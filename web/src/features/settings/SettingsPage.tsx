import { useState } from "react";
import { Select, TextInput, Group } from "@mantine/core";
import type { Library } from "../../gen/mymedia/v1/system_pb";
import { useAction } from "../setup/useAction";
import { SegmentedControl, useMantineColorScheme, Button } from "@mantine/core";
import { useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { statusOptions, api } from "../../api/client";
import { Settings } from "../setup/Settings";
import { Review } from "../setup/Libraries";

export function SettingsPage() {
  const { colorScheme, setColorScheme } = useMantineColorScheme();
  const status = useQuery(statusOptions);
  const data = status.data;
  const libs = useQuery({
    queryKey: ["libraries"],
    queryFn: () => api.listLibraries({}),
    enabled: !!data?.initialized,
    staleTime: 0,
  });
  return (
    <main className="settingsPage">
      <div className="heading">
        <h1>设置</h1>
      </div>
      <div className="prefLayout">
        <aside className="prefLinks">
          {[
            ["appearance", "外观"],
            ["runtime", "运行设置"],
            ["database", "数据库与缓存"],
            ["services", "外部服务"],
            ["naming", "文件命名"],
            ["review", "配置汇总"],
          ]
            .filter(
              ([id]) =>
                id === "appearance" ||
                (data?.initialized && (id !== "naming" || libs.data?.libraries.length)),
            )
            .map(([id, name]) => (
              <a key={id} href={"#" + id}>
                {name}
              </a>
            ))}
        </aside>
        <div className="prefBody">
          <section id="appearance" className="panel appearance">
            <div>
              <h2>外观</h2>
              <p>仅在当前浏览器生效</p>
            </div>
            <SegmentedControl
              aria-label="外观模式"
              value={colorScheme}
              onChange={(v) => {
                if (v === "light" || v === "dark" || v === "auto") setColorScheme(v);
              }}
              data={[
                { value: "auto", label: "跟随系统" },
                { value: "light", label: "浅色" },
                { value: "dark", label: "深色" },
              ]}
            />
          </section>
          {status.isError ? (
            <Button onClick={() => void status.refetch()}>重新连接</Button>
          ) : !data ? (
            <p>正在读取设置…</p>
          ) : !data.initialized ? (
            <Link to="/setup">前往媒体库完成首次配置</Link>
          ) : (
            <>
              <Settings data={data} refresh={() => void status.refetch()} />
              {libs.isError ? (
                <p role="alert">无法读取媒体库配置</p>
              ) : (
                libs.data && (
                  <>
                    {!!libs.data.libraries.length && (
                      <Templates
                        libraries={libs.data.libraries}
                        refresh={() => void libs.refetch()}
                      />
                    )}
                    <Review data={data} libraries={libs.data.libraries} />
                  </>
                )
              )}
            </>
          )}
        </div>
      </div>
    </main>
  );
}

function Templates({ libraries, refresh }: { libraries: Library[]; refresh: () => void }) {
  const [id, choose] = useState("");
  const lib = libraries.find((l) => l.id === id) ?? libraries[0];
  return (
    <section className="panel" id="naming">
      <Group justify="space-between">
        <h2>文件命名</h2>
        <Select
          aria-label="命名媒体库"
          value={lib.id}
          data={libraries.map((l) => ({ label: l.name, value: l.id }))}
          onChange={(v) => choose(v ?? "")}
        />
      </Group>
      <Template key={lib.id} lib={lib} refresh={refresh} />
    </section>
  );
}
function Template({ lib, refresh }: { lib: Library; refresh: () => void }) {
  const episodic = ["series", "anime"].includes(lib.kind);
  const [value, set] = useState(lib.naming);
  const { run, busy, feedback } = useAction();
  const base = episodic
    ? "{title} ({year})/Season {season}/{title}.S{season}E{episode}"
    : "{title} ({year})/{title} ({year})";
  const sample: Record<string, string> = {
    title: episodic ? "星际漫游" : "月球来信",
    year: "2025",
    quality: "1080p",
    season: "01",
    episode: "02",
    group: "Group",
    tags: "HEVC",
  };
  const preview =
    (value.includes("/") ? "" : "{title}/" + (episodic ? "Season {season}/" : "")) +
    value +
    (episodic && !value.split("/").at(-1)?.includes("{episode}") ? ".S01E02" : "");
  return (
    <div className="nameOptions">
      <p>仅在执行文件整理时使用。扫描不会更改文件名。</p>
      <Group gap="xs">
        {[
          [episodic ? "按季归档" : "片名与年份", base],
          ["添加画质", base + " {quality}"],
          ["简洁", "{title}"],
        ].map(([label, pattern]) => (
          <Button
            key={label}
            aria-pressed={value === pattern}
            variant={value === pattern ? "light" : "default"}
            onClick={() => set(pattern)}
          >
            {label}
          </Button>
        ))}
      </Group>
      <TextInput label="命名模板" value={value} onChange={(e) => set(e.currentTarget.value)} />
      <p>
        示例　
        <code>
          {preview.replace(/\{(\w+)\}/g, (raw, k) => (k === "clean" ? "" : (sample[k] ?? raw)))}.mkv
        </code>
      </p>
      <details>
        <summary>可用字段</summary>
        <p>
          {"{title} 片名 · {year} 年份 · {quality} 画质"}
          {episodic && " · {season} 季 · {episode} 集"}。用 / 分隔目录。默认保留字幕组及编码标签，
          {"{group}、{tags}"} 可单独保留，{"{clean}"} 均不保留。
        </p>
      </details>
      <Group>
        <Button
          loading={busy}
          disabled={!value.trim() || value === lib.naming}
          onClick={() =>
            run(async () => {
              const latest = (await api.listLibraries({})).libraries.find(
                (row) => row.id === lib.id,
              );
              if (!latest) return "媒体库不存在";
              await api.updateLibrary({
                id: lib.id,
                cron: latest.cron,
                idleOnly: latest.idleOnly,
                naming: value,
              });
              refresh();
              return "命名模板已保存";
            })
          }
        >
          保存命名模板
        </Button>
        {feedback}
      </Group>
    </div>
  );
}
