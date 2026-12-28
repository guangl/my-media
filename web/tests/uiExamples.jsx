import { Button, Switch } from "@mantine/core";
import { Compass, Film, RotateCcw, Tv } from "lucide-react";
import { useState } from "react";
import { ChoiceGroup } from "../src/features/ui/ChoiceGroup";
import { FilterChips } from "../src/features/ui/FilterChips";
import { Notice } from "../src/features/ui/Notice";
import { NumberStepper } from "../src/features/ui/NumberStepper";
import { Panel } from "../src/features/ui/Panel";
import { SearchField } from "../src/features/ui/SearchField";
import { ValueSlider } from "../src/features/ui/ValueSlider";
import "./uiExamples.css";

const titles = [
  { title: "月球来信", kind: "电影", year: 2025, Icon: Film },
  { title: "暮色山海", kind: "剧集", year: 2024, Icon: Tv },
  { title: "海岸线", kind: "纪录片", year: 2023, Icon: Compass },
];

export function FilterExample() {
  const [term, setTerm] = useState("");
  const [kinds, setKinds] = useState([]);
  const matches = titles.filter(
    ({ title, kind }) => title.includes(term.trim()) && (!kinds.length || kinds.includes(kind)),
  );
  return (
    <Panel
      id="search"
      title="搜索与筛选"
      actions={
        <span className="demoCount" role="status">
          找到 {matches.length} 部作品
        </span>
      }
    >
      <div className="demoFilter">
        <SearchField
          aria-label="搜索示例片名"
          placeholder="搜索示例片名"
          value={term}
          onChange={setTerm}
        />
        <FilterChips
          label="筛选作品类型"
          multiple
          value={kinds}
          onChange={setKinds}
          options={titles.map(({ kind }) => ({ label: kind, value: kind }))}
        />
      </div>
      {matches.length ? (
        <ul className="demoMatches" aria-label="筛选结果">
          {matches.map(({ title, kind, year, Icon }) => (
            <li key={title}>
              <Icon size={19} aria-hidden />
              <span>{title}</span>
              <small>
                {kind} · {year}
              </small>
            </li>
          ))}
        </ul>
      ) : (
        <Notice
          action={{
            label: "重置筛选",
            onClick: () => {
              setTerm("");
              setKinds([]);
            },
          }}
        >
          没有符合条件的作品
        </Notice>
      )}
    </Panel>
  );
}

export function CaptionExample() {
  const [size, setSize] = useState("22");
  const [opacity, setOpacity] = useState(55);
  const [locked, setLocked] = useState(false);
  const valid = Number.isInteger(+size) && +size >= 12 && +size <= 36;
  return (
    <Panel
      id="numbers"
      title="数值调节"
      actions={
        <Switch
          label="禁用调节"
          labelPosition="left"
          checked={locked}
          onChange={(e) => setLocked(e.currentTarget.checked)}
        />
      }
    >
      <div className="demoCaption">
        <div className="demoScene">
          <span
            style={{
              fontSize: valid ? +size : 22,
              backgroundColor: "rgba(0,0,0," + opacity / 100 + ")",
            }}
          >
            海风吹过，灯塔亮了。
          </span>
        </div>
        <div className="demoAdjust">
          <div>
            <span>背景不透明度</span>
            <ValueSlider
              label="背景不透明度"
              value={opacity}
              min={0}
              max={100}
              unit="%"
              onChange={setOpacity}
              disabled={locked}
            />
          </div>
          <div>
            <span>字幕字号</span>
            <NumberStepper
              label="字幕字号"
              hideLabel
              value={size}
              min={12}
              max={36}
              onChange={setSize}
              error={!valid && "请输入 12 至 36 的整数"}
              disabled={locked}
            />
          </div>
          <Button
            size="compact-sm"
            variant="subtle"
            leftSection={<RotateCcw size={15} aria-hidden />}
            disabled={locked || (size === "22" && opacity === 55)}
            onClick={() => {
              setSize("22");
              setOpacity(55);
            }}
          >
            还原字幕
          </Button>
        </div>
      </div>
    </Panel>
  );
}

const notices = [
  { value: "info", label: "提示", text: "下载队列中还有 2 集等待开始。" },
  { value: "success", label: "成功", text: "2 集已下载，可以离线观看。" },
  { value: "warning", label: "警告", text: "本机剩余空间不足，下载已暂停。" },
  { value: "error", label: "失败", text: "下载失败，请检查服务器连接。" },
];

export function NoticeExample() {
  const [kind, setKind] = useState("info");
  return (
    <Panel id="notices" title="操作反馈">
      <div className="demoNotice">
        <ChoiceGroup label="反馈状态" value={kind} options={notices} onChange={setKind} />
        <Notice
          kind={kind}
          action={
            kind === "error" ? { label: "重试", onClick: () => setKind("success") } : undefined
          }
        >
          {notices.find((item) => item.value === kind).text}
        </Notice>
      </div>
    </Panel>
  );
}
