import { SubscriptionSettings } from "../subscriptions/SubscriptionSettings";
import { Apprise } from "./Apprise";
import { Segments } from "../segments/Segments";
import { FilePenLine, Folder, FileVideo, Check } from "lucide-react";
import { useRef, useState } from "react";
import { flushSync } from "react-dom";
import { Select, TextInput, Group } from "@mantine/core";
import type { Library } from "../../gen/mymedia/v1/system_pb";
import { useAction } from "../common/useAction";
import { SegmentedControl, useMantineColorScheme, Button } from "@mantine/core";
import { useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { statusOptions, api } from "../../api/client";
import { Settings } from "../configuration/Settings";
import { Review } from "../configuration/Libraries";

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
            ["subscriptions", "订阅"],
            ["runtime", "运行设置"],
            ["database", "数据库与缓存"],
            ["services", "外部服务"],
            ["notifications", "通知管理"],
            ["skipping", "片头片尾"],
            ["naming", "文件命名"],
            ["review", "配置汇总"],
          ]
            .filter(
              ([id]) =>
                id === "appearance" ||
                id === "subscriptions" ||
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
          <SubscriptionSettings />
          {status.isError ? (
            <Button onClick={() => void status.refetch()}>重新连接</Button>
          ) : !data ? (
            <p>正在读取设置…</p>
          ) : !data.initialized ? (
            <Link to="/setup">前往媒体库完成首次配置</Link>
          ) : (
            <>
              <Settings data={data} refresh={() => void status.refetch()} />
              <Apprise />
              <Segments />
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
      <div className="panelHead">
        <div>
          <h2>
            <FilePenLine aria-hidden />
            文件命名
          </h2>
          <p>仅在整理文件时生效，扫描不会改名。</p>
        </div>
        <Select
          aria-label="命名媒体库"
          value={lib.id}
          data={libraries.map((l) => ({ label: l.name, value: l.id }))}
          onChange={(v) => choose(v ?? "")}
        />
      </div>
      <Template key={lib.id} lib={lib} refresh={refresh} />
    </section>
  );
}
function Template({ lib, refresh }: { lib: Library; refresh: () => void }) {
  const episodic = ["series", "anime", "documentary"].includes(lib.kind);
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
  const input = useRef<HTMLInputElement>(null);
  const selection = useRef<[number, number] | null>(null);
  const autoEpisode = episodic && !value.split("/").at(-1)?.includes("{episode}");
  const flat = value.startsWith("{flat}");
  const preserve = flat && lib.roots.every((root) => root.endsWith("/.private-video"));
  const preview = preserve
    ? "原文件名"
    : (flat || value.includes("/") ? "" : "{title}/" + (episodic ? "Season {season}/" : "")) +
      value.replace(/^\{flat\}/, "") +
      (flat && episodic && !value.includes("{year}") ? " ({year})" : "") +
      (flat && episodic ? " [tmdbid=12345]" : "") +
      (autoEpisode ? ".S01E02" : "");
  const parts = preview
    .replace(/\{(\w+)\}/g, (raw, k) => (k === "clean" ? "" : (sample[k] ?? raw)))
    .split("/");
  const filename = parts.pop();
  const fields: Record<string, string> = {
    title: "片名",
    year: "年份",
    quality: "画质",
    ...(episodic ? { season: "季", episode: "集" } : {}),
    group: "字幕组",
    tags: "编码标签",
    clean: "去除标签",
  };
  function insert(key: string) {
    const el = input.current;
    if (!el) return;
    const [start, end] = selection.current ?? [value.length, value.length];
    const token = "{" + key + "}";
    flushSync(() => set(value.slice(0, start) + token + value.slice(end)));
    el.focus();
    el.setSelectionRange(start + token.length, start + token.length);
  }
  return (
    <div className="nameOptions">
      <div className="presets">
        {[
          ["平铺到库根目录", "{flat}{title}"],
          [episodic ? "按季归档" : "片名与年份", base],
          ["添加画质", base + " {quality}"],
          ["简洁", "{title}"],
        ].map(([label, pattern]) => (
          <button
            type="button"
            key={label}
            aria-pressed={value === pattern}
            onClick={() => {
              selection.current = null;
              set(pattern);
            }}
          >
            {value === pattern && <Check size={15} aria-hidden />}
            {label}
          </button>
        ))}
      </div>
      <TextInput
        ref={input}
        onBlur={(e) => {
          const el = e.currentTarget;
          selection.current = [el.selectionStart ?? value.length, el.selectionEnd ?? value.length];
        }}
        label="命名模板"
        value={value}
        onChange={(e) => set(e.currentTarget.value)}
      />
      <div className="namePreview" aria-live="polite">
        <h3>整理预览</h3>
        {value.trim() ? (
          <>
            <div>
              <Folder size={17} aria-hidden />
              <span>{flat ? "库根目录" : parts.join(" / ")}</span>
            </div>
            <div>
              <FileVideo size={17} aria-hidden />
              <strong>{filename}.mkv</strong>
            </div>
            <p>
              {preserve &&
                "保留原文件名中的番号、分段和版本，去掉站点前缀、开头的 @ 和末尾的清晰度、日期、TMDB 编号。"}
              {flat &&
                !preserve &&
                (episodic
                  ? "不创建子目录，保留已知年份和路径中的 TMDB 编号。"
                  : "电影直接平铺，不自动追加年份、TMDB 编号或画质标签。")}
              {!flat &&
                !value.includes("/") &&
                (episodic ? "自动创建片名和季目录。" : "自动创建片名目录。")}
              {autoEpisode && "自动补齐季集号。"}
            </p>
          </>
        ) : (
          <p>输入命名模板后查看示例。</p>
        )}
      </div>
      <details>
        <summary>可用字段</summary>
        <p>点击字段插入模板，用 / 分隔目录。必须包含片名。</p>
        <div className="templateFields">
          {Object.entries(fields).map(([key, label]) => (
            <button type="button" key={key} onClick={() => insert(key)}>
              {label} <code>{"{" + key + "}"}</code>
            </button>
          ))}
        </div>
        <p>
          默认保留字幕组和编码标签。指定 {"{group}"} 或 {"{tags}"} 时只保留所选内容，使用{" "}
          {"{clean}"} 可取消自动保留。
        </p>
      </details>
      <Group justify="flex-end">
        {feedback}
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
      </Group>
    </div>
  );
}
