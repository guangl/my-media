import { useQuery } from "@tanstack/react-query";
import { ChevronLeft, ChevronRight, List, Minus, Plus, Type, X } from "lucide-react";
import { useRef, useState } from "react";
import { readChapter } from "../../api/localMedia";
import type { LocalPlayerProps } from "../localMedia/player";
import { ChoiceGroup } from "../ui/ChoiceGroup";
import { Notice } from "../ui/Notice";
import { ChapterDirectory } from "./ChapterDirectory";
import { ChapterText } from "./ChapterText";
import { defaults, loadAppearance, saveAppearance, splitChapter } from "./reading";
import type { Appearance } from "./reading";
import "./novel.css";

function ReadingSettings({
  value,
  onChange,
}: {
  value: Appearance;
  onChange: (value: Appearance) => void;
}) {
  return (
    <div className="novelSettings">
      <div className="novelSize">
        字号
        <button
          type="button"
          aria-label="减小字号"
          disabled={value.size <= 14}
          onClick={() => onChange({ ...value, size: value.size - 1 })}
        >
          <Minus size={18} aria-hidden />
        </button>
        <output>{value.size}</output>
        <button
          type="button"
          aria-label="增大字号"
          disabled={value.size >= 32}
          onClick={() => onChange({ ...value, size: value.size + 1 })}
        >
          <Plus size={18} aria-hidden />
        </button>
      </div>
      行距
      <ChoiceGroup
        label="行距"
        value={value.spacing}
        options={[
          { value: "compact", label: "紧凑" },
          { value: "normal", label: "标准" },
          { value: "loose", label: "宽松" },
        ]}
        onChange={(spacing) => onChange({ ...value, spacing })}
      />
      主题
      <ChoiceGroup
        label="阅读主题"
        value={value.theme}
        options={[
          { value: "auto", label: "跟随应用" },
          { value: "paper", label: "暖纸" },
          { value: "night", label: "夜间" },
        ]}
        onChange={(theme) => onChange({ ...value, theme })}
      />
      <button className="novelReset" type="button" onClick={() => onChange(defaults)}>
        恢复默认设置
      </button>
    </div>
  );
}

export function NovelReader({
  item,
  source,
  units,
  index,
  onIndexChange,
  resume,
  initial,
  report,
}: LocalPlayerProps) {
  const [appearance, setAppearance] = useState(loadAppearance);
  const [panel, setPanel] = useState<"directory" | "settings" | null>(null);
  const directory = useRef<HTMLButtonElement>(null);
  const settings = useRef<HTMLButtonElement>(null);
  const url = source + index;
  const chapter = useQuery({
    queryKey: ["novel", url],
    queryFn: async ({ signal }) => splitChapter(await readChapter(url, signal)),
    staleTime: Infinity,
    gcTime: 0,
    retry: false,
  });
  const unit = units[index];
  function dismiss() {
    setPanel(null);
    (panel === "directory" ? directory : settings).current?.focus({ preventScroll: true });
  }

  return (
    <div
      className="novelReader"
      data-mantine-escape-popover={panel ? "true" : undefined}
      data-theme={appearance.theme}
      data-spacing={appearance.spacing}
      onKeyDown={(event) => {
        if (event.key === "Escape" && panel && !event.nativeEvent.isComposing) {
          event.stopPropagation();
          event.preventDefault();
          dismiss();
        }
      }}
    >
      <div className="novelBar">
        <button
          type="button"
          ref={directory}
          aria-expanded={panel === "directory"}
          onClick={() => setPanel(panel === "directory" ? null : "directory")}
        >
          <List size={18} aria-hidden />
          目录
        </button>
        <span aria-live="polite">
          {unit.group && unit.group + " · "}
          {unit.title}
        </span>
        <button
          type="button"
          ref={settings}
          aria-label="阅读设置"
          aria-expanded={panel === "settings"}
          onClick={() => setPanel(panel === "settings" ? null : "settings")}
        >
          <Type size={18} aria-hidden />
          设置
        </button>
      </div>
      <div className="novelStage">
        <div className="novelContent" inert={!!panel}>
          {chapter.data ? (
            <ChapterText
              key={url}
              item={item}
              index={index}
              resume={resume}
              initial={initial}
              report={report}
              title={unit.title}
              parts={chapter.data}
              size={appearance.size}
            />
          ) : chapter.isError ? (
            <Notice kind="error" action={{ label: "重试", onClick: () => void chapter.refetch() }}>
              {chapter.error instanceof TypeError
                ? "无法连接服务，请重试。"
                : chapter.error.message || "本章读取失败。"}
            </Notice>
          ) : (
            <span role="status">正在读取章节…</span>
          )}
          <div className="novelBar">
            <button type="button" disabled={index === 0} onClick={() => onIndexChange(index - 1)}>
              <ChevronLeft size={18} aria-hidden />
              上一章
            </button>
            <span>
              {index + 1} / {units.length}
            </span>
            <button
              type="button"
              disabled={index + 1 >= units.length}
              onClick={() => onIndexChange(index + 1)}
            >
              下一章
              <ChevronRight size={18} aria-hidden />
            </button>
          </div>
        </div>
        {panel && (
          <div className="novelOverlay">
            <button
              className="novelShade"
              type="button"
              tabIndex={-1}
              aria-label="返回正文"
              onClick={dismiss}
            />
            <aside data-panel={panel}>
              <div className="novelPanelTitle">
                {panel === "directory" ? "章节目录" : "阅读设置"}
                <button
                  type="button"
                  aria-label={panel === "directory" ? "关闭目录" : "关闭阅读设置"}
                  onClick={dismiss}
                >
                  <X size={18} aria-hidden />
                </button>
              </div>
              {panel === "directory" ? (
                <ChapterDirectory
                  units={units}
                  index={index}
                  onIndexChange={(i) => {
                    dismiss();
                    onIndexChange(i);
                  }}
                />
              ) : (
                <ReadingSettings
                  value={appearance}
                  onChange={(value) => {
                    setAppearance(value);
                    saveAppearance(value);
                  }}
                />
              )}
            </aside>
          </div>
        )}
      </div>
    </div>
  );
}
